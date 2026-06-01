extern crate alloc;
use alloc::vec::Vec;
use crate::{constants::EXPECTED_PACKETS_PER_TICK, packet::source::SourcePacket, receive_store::block_decoder::BlockDecoder, types::SequenceNumber};

pub struct DecoderOutbox {
    pub decoded_blocks: Vec<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
}

impl DecoderOutbox {
    pub fn new() -> Self {
        Self {
            decoded_blocks: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) { self.decoded_blocks.clear(); }
}

pub struct DecoderTracingOutbox {
    pub block_decoded: Vec<(u64, SequenceNumber, u8)>,
    pub decoder_to_receive_store_drops: Vec<(u64, SequenceNumber)>,
}

impl DecoderTracingOutbox {
    pub fn new() -> Self {
        Self {
            block_decoded: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            decoder_to_receive_store_drops: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.block_decoded.clear();
        self.decoder_to_receive_store_drops.clear();
    }
}

pub trait DecoderTracingRecorder {
    fn record_block_decoded(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8) {}
}
impl DecoderTracingRecorder for () {}

pub struct DecoderCore;

impl DecoderCore {
    pub fn new() -> Self { Self }

    pub fn process_decoding_jobs(
        &mut self,
        jobs: impl Iterator<Item = (BlockDecoder, SequenceNumber, u8)>,
        now_raw_nanos: u64,
        outbox: &mut DecoderOutbox,
        tracing: &mut impl DecoderTracingRecorder,
    ) {
        for (mut block_decoder, base_seqn, k) in jobs {
            tracing.record_block_decoded(now_raw_nanos, base_seqn, k);
            let decoded = block_decoder.decode().unwrap_or_default();
            outbox.decoded_blocks.push((decoded, base_seqn, k));
        }
    }
}