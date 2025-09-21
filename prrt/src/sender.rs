use std::{
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use crate::{
    constants::{DECODER_POLLING_INTERVAL, LAZY_CYCLE_CODING_START_OFFSET},
    encoder::block_code::CodeBlock,
    packet::{ParityPacket, SourcePacket},
    threading::spawn_polling_thread,
    types::{
        AtomicSequenceNumberStore, LayeredTimeWheel, Timestamp, sequence_number::SeqNInnerType,
    },
};

use rtrb::{Consumer, Producer};
#[cfg(not(feature = "dtls"))]
use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
use dtls::Sock as UnderlyingSock;

pub(crate) enum SourcePacketOrBlock {
    Sourcepacket(SourcePacket),
    Block(CodeBlock),
}

#[derive(Debug)]
enum ParityPacketOrEncodingJob {
    ParityPacket(ParityPacket),
    EncodingJob((u8, Arc<CodeBlock>)),
}

pub struct Sender {
    sender_from_controller: Consumer<SourcePacketOrBlock>,
    sender_to_encoder: Producer<(u8, Arc<CodeBlock>)>,
    sender_from_encoder: Consumer<(ParityPacket, Option<Timestamp>)>,
    pub underlying_sock: Arc<UnderlyingSock>,
    terminate: Arc<AtomicBool>,
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    timewheel: LayeredTimeWheel<ParityPacketOrEncodingJob>,
}

impl Sender {
    pub fn new(
        sender_from_controller: Consumer<SourcePacketOrBlock>,
        sender_from_encoder: Consumer<(ParityPacket, Option<Timestamp>)>,
        sender_to_encoder: Producer<(u8, Arc<CodeBlock>)>,
        underlying_sock: Arc<UnderlyingSock>,
        terminate: Arc<AtomicBool>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    ) -> Self {
        Self {
            sender_from_controller,
            sender_from_encoder,
            sender_to_encoder,
            underlying_sock,
            terminate,
            sender_seqn_store,
            timewheel: LayeredTimeWheel::new(),
        }
    }

    fn send_packet(&self, message: &[u8]) {
        match self.underlying_sock.send(message) {
            Ok(_bytes) => (),
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                eprintln!(
                    "ERROR: Sender source async send call failed, underlying socket busy, dropping the packet"
                );
            }
            Err(e) => {
                eprintln!(
                    "FATAL: Sender source encountered IO error on underlying socket: {e}. Shutting down."
                );
                self.terminate.store(true, Ordering::Relaxed);
            }
        };
    }

    fn send_encoding_job(&mut self, cycle: u8, block: Arc<CodeBlock>) {
        self.sender_to_encoder
            .push((cycle, block))
            .unwrap_or_else(|e| {
                eprintln!("ERROR SENDER: sender_to_encoder ring-buffer full, dropping packet: {e}")
            });
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-sender", DECODER_POLLING_INTERVAL, move || {
            // 1. Handle controller messages
            while let Ok(message) = self.sender_from_controller.pop() {
                match message {
                    SourcePacketOrBlock::Sourcepacket(mut source_packet) => {
                        source_packet.set_tsval(Timestamp::now()).unwrap();
                        self.send_packet(&source_packet.bytes);
                    }
                    SourcePacketOrBlock::Block(code_block) => {
                        let block: Arc<CodeBlock> = Arc::new(code_block);
                        if block.np.len() == 1 {
                            // only 0th cycle.
                            self.send_encoding_job(0, block);
                        } else if block.np.len() > 1 {
                            // Schedule 0th cycle and put next cycle into the timewheel.
                            self.send_encoding_job(0, Arc::clone(&block));

                            let next_send_deadline: Timestamp =
                                block.cycle_start_time + block.cycle_interval_us;
                            let encoding_job_start = next_send_deadline
                                - LAZY_CYCLE_CODING_START_OFFSET.as_micros() as u64;
                            self.timewheel.insert(
                                ParityPacketOrEncodingJob::EncodingJob((1, block)),
                                encoding_job_start,
                            );
                        }
                    }
                }
            }

            // 2. Handle encoder parity packets
            while let Ok((mut parity_packet, send_time)) = self.sender_from_encoder.pop() {
                match send_time {
                    Some(deadline) => self.timewheel.insert(
                        ParityPacketOrEncodingJob::ParityPacket(parity_packet),
                        deadline,
                    ),
                    None => {
                        parity_packet.set_tsval(Timestamp::now()).unwrap();
                        self.send_packet(&parity_packet.bytes);
                    }
                }
            }

            // 3. Handle scheduled parity packets
            let expired = self.timewheel.advance().into_iter().flatten();
            for (_deadline, parity_packet_or_encoding_job) in expired {
                match parity_packet_or_encoding_job {
                    ParityPacketOrEncodingJob::ParityPacket(mut parity_packet) => {
                        println!(
                            "INFO: SENDER send parity packet with base-seq {} and block-position {:?}",
                            parity_packet.base_sequence_number().unwrap(),
                            parity_packet.block_index().unwrap()
                        );
                        parity_packet.set_tsval(Timestamp::now()).unwrap();
                        self.send_packet(&parity_packet.bytes);
                    }
                    ParityPacketOrEncodingJob::EncodingJob((cycle, block)) => {
                        // 1. check if the cycle is still needed:
                        let base_sequence_number = block.base_sequence_number;
                        // TODO: also count how many parity packets i have acknowledged for that base seq.
                        let acknowledged_packets: u32 = self.sender_seqn_store.count_ones_in_range(
                            base_sequence_number.into(),
                            base_sequence_number
                                .wrapping_add(block.k as SeqNInnerType)
                                .into(),
                        );
                        if acknowledged_packets == block.k as u32 {
                            continue;
                        }
                        let next_cycle = cycle as usize + 1;
                        if next_cycle < block.np.len() {
                            let next_send_deadline: Timestamp = block.cycle_start_time
                                + (next_cycle as u64 * block.cycle_interval_us);
                            let encoding_job_start = next_send_deadline
                                - LAZY_CYCLE_CODING_START_OFFSET.as_micros() as u64;
                            self.timewheel.insert(
                                ParityPacketOrEncodingJob::EncodingJob((
                                    next_cycle as u8,
                                    Arc::clone(&block),
                                )),
                                encoding_job_start,
                            );
                        }
                        self.send_encoding_job(cycle, block);
                    }
                }
            }

            // 4. check if we should terminate.
            !self.terminate.load(Ordering::Relaxed)
        })
    }
}
