extern crate alloc;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::{
    constants::{EXPECTED_PACKETS_PER_TICK, LAZY_CYCLE_CODING_START_OFFSET}, 
    encoder::block_encoder::CodeBlock, 
    packet::{ParityPacket, SourcePacket}, 
    types::{AtomicSequenceNumberStore, LayeredTimeWheel, SequenceNumber, Timestamp, sequence_number::SeqNInnerType, time_wheel::{TimeWheelTracer, TimeWheelTracingData}}
};

pub enum SourcePacketOrBlock {
    Sourcepacket(Arc<SourcePacket>),
    Block(CodeBlock),
}

pub struct SenderOutbox {
    pub send_source: Vec<Arc<SourcePacket>>,
    pub send_parity: Vec<ParityPacket>,
    pub encoding_jobs: Vec<(u8, Arc<CodeBlock>)>,
}

impl SenderOutbox {
    pub fn new() -> Self {
        Self {
            send_source: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            send_parity: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            encoding_jobs: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK), 
        }
    }

    pub fn clear(&mut self) {
        self.send_source.clear();
        self.send_parity.clear();
        self.encoding_jobs.clear();
    }
}

pub struct SenderTracingOutbox {
    pub source_scheduled: Vec<(u64, SequenceNumber)>,
    pub parity_scheduled: Vec<(u64, SequenceNumber, u8, u8)>,
    pub encoding_scheduled: Vec<(u64, u8, SequenceNumber)>,
    
    pub time_wheel: TimeWheelTracingData,
}

impl SenderTracingOutbox {
    pub fn new() -> Self {
        Self {
            source_scheduled: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            parity_scheduled: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            encoding_scheduled: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            time_wheel: TimeWheelTracingData::new(),
        }
    }

    pub fn clear(&mut self) {
        self.source_scheduled.clear();
        self.parity_scheduled.clear();
        self.encoding_scheduled.clear();
        
        self.time_wheel.clear();
    }
}

pub trait SenderTracingRecorder: TimeWheelTracer {
    fn record_source_scheduled(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_parity_scheduled(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8, index: u8) {}
    fn record_encoding_job_scheduled(&mut self, now_nanos: u64, cycle: u8, base_seq: SequenceNumber) {}
}

impl SenderTracingRecorder for () {}


#[derive(Debug)]
pub enum ParityPacketOrEncodingJob {
    ParityPacket(ParityPacket),
    EncodingJob((u8, Arc<CodeBlock>)),
}

pub struct SenderCore {
    timewheel: LayeredTimeWheel<ParityPacketOrEncodingJob>,
}

impl SenderCore {
    pub fn new(now: Timestamp) -> Self {
        Self {
            timewheel: LayeredTimeWheel::new(now),
        }
    }

    pub fn process_controller_messages(
        &mut self,
        messages: impl Iterator<Item = SourcePacketOrBlock>,
        now_raw_nanos: u64,
        outbox: &mut SenderOutbox,
        tracing: &mut impl SenderTracingRecorder,
    ) {
        for msg in messages {
            match msg {
                SourcePacketOrBlock::Sourcepacket(source_packet) => {
                    tracing.record_source_scheduled(now_raw_nanos, source_packet.seq().unwrap());
                    outbox.send_source.push(source_packet);
                }
                SourcePacketOrBlock::Block(code_block) => {
                    let block = Arc::new(code_block);
                    if block.np.len() == 1 {
                        outbox.encoding_jobs.push((0, block));
                    } else if block.np.len() > 1 {
                        outbox.encoding_jobs.push((0, Arc::clone(&block)));
                        let next_send_deadline = block.cycle_start_time + block.cycle_interval_us;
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
    }

    pub fn process_encoder_messages(
        &mut self,
        messages: impl Iterator<Item = (ParityPacket, Option<Timestamp>)>,
        now_raw_nanos: u64,
        outbox: &mut SenderOutbox,
        tracing: &mut impl SenderTracingRecorder,
    ) {
        for (parity_packet, send_time) in messages {
            tracing.record_parity_scheduled(
                now_raw_nanos,
                parity_packet.base_sequence_number().unwrap(),
                parity_packet.block_k().unwrap().into(),
                parity_packet.block_index().unwrap().into(),
            );

            match send_time {
                Some(deadline) => self.timewheel.insert(
                    ParityPacketOrEncodingJob::ParityPacket(parity_packet),
                    deadline,
                ),
                None => {
                    outbox.send_parity.push(parity_packet);
                }
            }
        }
    }

    pub fn tick(
        &mut self,
        now: Timestamp,
        now_raw_nanos: u64,
        receiver_seqn_store: &AtomicSequenceNumberStore,
        outbox: &mut SenderOutbox,
        tracing: &mut impl SenderTracingRecorder,
    ) {
        let expired = self.timewheel.advance(now, tracing).into_iter().flatten();

        for (_deadline, parity_packet_or_encoding_job) in expired {
            match parity_packet_or_encoding_job {
                ParityPacketOrEncodingJob::ParityPacket(parity_packet) => {
                    outbox.send_parity.push(parity_packet);
                }
                ParityPacketOrEncodingJob::EncodingJob((cycle, block)) => {
                    let base_sequence_number = block.base_sequence_number;
                    let acknowledged_packets  = receiver_seqn_store.count_ones_in_range(
                        base_sequence_number.into(),
                        base_sequence_number.wrapping_add(block.k as SeqNInnerType).into(),
                    );

                    if acknowledged_packets == block.k as u32 {
                        continue;
                    }

                    let next_cycle = cycle as usize + 1;
                    if next_cycle < block.np.len() {
                        let next_send_deadline =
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
                        tracing.record_encoding_job_scheduled(
                            now_raw_nanos,
                            next_cycle as u8, 
                            block.base_sequence_number
                        );
                    }
                    outbox.encoding_jobs.push((cycle, block));
                }
            }
        }
    }
}