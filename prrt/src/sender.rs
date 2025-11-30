use std::{
    collections::VecDeque,
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use crate::{
    constants::{
        LAZY_CYCLE_CODING_START_OFFSET, PRRT_TICK_DURATION, TRACE_BUFFER_SIZE_PARITY_MESSAGES,
        TRACE_BUFFER_SIZE_POLLING, TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    },
    encoder::block_encoder::CodeBlock,
    impl_tracer,
    packet::{ParityPacket, SourcePacket},
    threading::spawn_thread_with_timer,
    types::{
        AtomicSequenceNumberStore, LayeredTimeWheel, ProtocolTime, SequenceNumber, Timestamp,
        sequence_number::SeqNInnerType, socket::UnderlyingSock,
    },
};

impl_tracer!(SenderTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    source_packet_scheduled: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    source_packet_send: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    parity_packet_scheduled: (u64, SequenceNumber, u8, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES, // ts, seqn, k, block_idx
    parity_packet_send: (u64, SequenceNumber, u8, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES, // ts, seqn, k, block_idx
    timewheel_advance_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    timewheel_advance_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    sender_to_encoder_drops: u64 = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
});

use rtrb::{Consumer, Producer};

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
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    timewheel: LayeredTimeWheel<ParityPacketOrEncodingJob>,

    send_source_queue: VecDeque<SourcePacket>,
    send_parity_queue: VecDeque<ParityPacket>,

    tracing: SenderTracing,
}

impl Sender {
    pub fn new(
        sender_from_controller: Consumer<SourcePacketOrBlock>,
        sender_from_encoder: Consumer<(ParityPacket, Option<Timestamp>)>,
        sender_to_encoder: Producer<(u8, Arc<CodeBlock>)>,
        underlying_sock: Arc<UnderlyingSock>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    ) -> Self {
        Self {
            sender_from_controller,
            sender_from_encoder,
            sender_to_encoder,
            underlying_sock,
            sender_seqn_store,
            timewheel: LayeredTimeWheel::new(),
            send_source_queue: VecDeque::new(),
            send_parity_queue: VecDeque::new(),

            tracing: SenderTracing::new("PRRT-sender"),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        // 1. Handle controller messages
        while let Ok(message) = self.sender_from_controller.pop() {
            match message {
                SourcePacketOrBlock::Sourcepacket(source_packet) => {
                    self.tracing
                        .source_packet_scheduled
                        .record((ProtocolTime::now_raw_nanos(), source_packet.seq().unwrap()));
                    self.send_source_queue.push_back(source_packet);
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
                        let encoding_job_start =
                            next_send_deadline - LAZY_CYCLE_CODING_START_OFFSET.as_micros() as u64;
                        self.timewheel.insert(
                            ParityPacketOrEncodingJob::EncodingJob((1, block)),
                            encoding_job_start,
                        );
                    }
                }
            }
        }

        // 2. Handle encoder parity packets
        while let Ok((parity_packet, send_time)) = self.sender_from_encoder.pop() {
            self.tracing.parity_packet_scheduled.record((
                ProtocolTime::now_raw_nanos(),
                parity_packet.base_sequence_number().unwrap(),
                parity_packet.block_k().unwrap().into(),
                parity_packet.block_index().unwrap().into(),
            ));
            match send_time {
                Some(deadline) => self.timewheel.insert(
                    ParityPacketOrEncodingJob::ParityPacket(parity_packet),
                    deadline,
                ),
                None => {
                    self.send_parity_queue.push_back(parity_packet);
                    // TODO: verify i do this in send_mmsg_iov: parity_packet.set_tsval(Timestamp::now()).unwrap();
                }
            }
        }

        // 3. Handle scheduled parity packets
        self.tracing
            .timewheel_advance_start
            .record(ProtocolTime::now_raw_nanos());
        let expired = self.timewheel.advance().into_iter().flatten();
        self.tracing
            .timewheel_advance_end
            .record(ProtocolTime::now_raw_nanos());

        for (_deadline, parity_packet_or_encoding_job) in expired {
            match parity_packet_or_encoding_job {
                ParityPacketOrEncodingJob::ParityPacket(parity_packet) => {
                    /*
                    println!(
                        "INFO: SENDER send parity packet with base-seq {} and block-position {:?}",
                        parity_packet.base_sequence_number().unwrap(),
                        parity_packet.block_index().unwrap()
                    ); */
                    self.send_parity_queue.push_back(parity_packet);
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
                        let next_send_deadline: Timestamp =
                            block.cycle_start_time + (next_cycle as u64 * block.cycle_interval_us);
                        let encoding_job_start =
                            next_send_deadline - LAZY_CYCLE_CODING_START_OFFSET.as_micros() as u64;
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

        // batch-send all queued messages
        if let Err(e) = self.underlying_sock.send_packets(
            &mut self.send_source_queue,
            &mut self.send_parity_queue,
            &mut self.tracing,
        ) {
            match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::Interrupted => (),
                _ => {
                    eprintln!("FATAL: Receiver encountered IO error: {e}. Shutting down.");
                    terminate.store(true, Ordering::Relaxed);
                }
            }
        }

        // If any of the channels is abandoned, terminate the socket.
        if self.sender_from_controller.is_abandoned()
            || self.sender_from_encoder.is_abandoned()
            || self.sender_to_encoder.is_abandoned()
        {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    fn send_encoding_job(&mut self, cycle: u8, block: Arc<CodeBlock>) {
        self.sender_to_encoder
            .push((cycle, block))
            .unwrap_or_else(|_e| {
                self.tracing
                    .sender_to_encoder_drops
                    .record(ProtocolTime::now_raw_nanos());
            });
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<SenderTracing> {
        spawn_thread_with_timer("PRRT-sender", PRRT_TICK_DURATION, move |timer| {
            // Main polling loop - controlled by Sender
            loop {
                // Wait for next tick
                let _count = timer.read();

                // Execute task with tracing
                self.tracing
                    .task_start
                    .record(ProtocolTime::now_raw_nanos());

                self.task(&terminate);

                self.tracing.task_end.record(ProtocolTime::now_raw_nanos());

                if terminate.load(Ordering::Relaxed) {
                    // Thread is shutting down.
                    break;
                }
            }

            // Return tracing data
            self.tracing
        })
    }
}
