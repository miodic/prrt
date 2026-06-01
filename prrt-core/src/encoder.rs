extern crate alloc;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub mod block_encoder;

use crate::{
    constants::EXPECTED_PACKETS_PER_TICK, encoder::block_encoder::CodeBlock, packet::ParityPacket, types::{SequenceNumber, Timestamp, cache::PacketBufferAllocator}
};

pub struct EncoderOutbox {
    pub parity_packets: Vec<(ParityPacket, Option<Timestamp>)>,
}

impl EncoderOutbox {
    pub fn new() -> Self {
        Self {
            parity_packets: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) { self.parity_packets.clear(); }
}

pub struct EncoderTracingOutbox {
    pub encoding_job_processed: Vec<(u64, u8, SequenceNumber)>,
    pub encoder_to_sender_drops: Vec<u64>,
}

impl EncoderTracingOutbox {
    pub fn new() -> Self {
        Self {
            encoding_job_processed: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            encoder_to_sender_drops: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.encoding_job_processed.clear();
        self.encoder_to_sender_drops.clear();
    }
}

pub trait EncoderTracingRecorder {
    fn record_encoding_job_processed(&mut self, now_nanos: u64, cycle: u8, base_seq: SequenceNumber) {}
}

impl EncoderTracingRecorder for () {}

pub struct EncoderCore;

impl EncoderCore {
    pub fn new() -> Self { Self }

    pub fn process_encoding_jobs(
        &mut self,
        jobs: impl Iterator<Item = (u8, Arc<CodeBlock>)>,
        now_raw_nanos: u64,
        outbox: &mut EncoderOutbox,
        allocator: &mut PacketBufferAllocator,
        tracing: &mut impl EncoderTracingRecorder,
    ) {
        for (cycle, block) in jobs {
            tracing.record_encoding_job_processed(now_raw_nanos, cycle, block.base_sequence_number);
            
            if cycle == 0 {
                for shard_idx in block.cycle_shard_indices(cycle as usize) {
                    if let Some(datagram) = allocator.get_tx_buffer() {
                        let parity_packet = block.encode_shard(shard_idx, datagram);
                        outbox.parity_packets.push((parity_packet, None));
                    }
                }
            } else {
                let send_deadline = block.cycle_start_time + (cycle as u64 * block.cycle_interval_us);
                for shard_idx in block.cycle_shard_indices(cycle as usize) {
                    if let Some(datagram) = allocator.get_tx_buffer() {
                        let parity_packet = block.encode_shard(shard_idx, datagram);
                        outbox.parity_packets.push((parity_packet, Some(send_deadline)));
                    }
                }
            }
        }
    }
}