use std::{ops::Range, sync::Arc};

use crate::{
    packet::{ParityPacket, application::ApplicationPacket},
    types::{SequenceNumber, Timestamp},
};

// TODO: implement this properly
pub(crate) mod binary;
use binary::BinaryBlockEncoder;

pub(crate) mod mds;
use mds::CauchyMdsBlockEncoder;

/// Trait for encoding parity shards from source packets
pub(crate) trait BlockEncoder: Send + Sync {
    fn encode_shard(
        &self,
        idx: u8,
        source_packets: &Vec<Arc<ApplicationPacket>>,
        max_len: usize,
    ) -> Vec<u8>;
}

/// Enum containing different encoding strategies
#[derive(Debug)]
pub(crate) enum CodeBlockEncoder {
    Mds(CauchyMdsBlockEncoder),
    Binary(BinaryBlockEncoder),
}

impl CodeBlockEncoder {
    fn encode_shard(
        &self,
        idx: u8,
        source_packets: &Vec<Arc<ApplicationPacket>>,
        max_len: usize,
    ) -> Vec<u8> {
        match self {
            CodeBlockEncoder::Mds(encoder) => encoder.encode_shard(idx, source_packets, max_len),
            CodeBlockEncoder::Binary(encoder) => encoder.encode_shard(idx, source_packets, max_len),
        }
    }
}

/// A code block containing source packets and encoding configuration
#[derive(Debug)]
pub(crate) struct CodeBlock {
    pub k: usize,
    pub np: Vec<u8>,
    np_prefix_sum: Vec<u8>,
    source_packets: Vec<Arc<ApplicationPacket>>,
    pub max_len: usize,
    pub base_sequence_number: SequenceNumber,
    pub cycle_interval_us: u64,
    pub cycle_start_time: Timestamp,
    encoder: CodeBlockEncoder,
}

impl CodeBlock {
    pub fn new(
        k: usize,
        np: Vec<u8>,
        cycle_interval_us: u64,
        base_sequence_number: SequenceNumber,
        encoder: CodeBlockEncoder,
    ) -> Self {
        let np_prefix_sum: Vec<u8> = np
            .iter()
            .scan(0u8, |sum, &x| {
                *sum += x;
                Some(*sum)
            })
            .collect();

        Self {
            k,
            np,
            np_prefix_sum,
            source_packets: Vec::with_capacity(k),
            max_len: 0,
            base_sequence_number,
            cycle_interval_us,
            cycle_start_time: Timestamp::now(),
            encoder,
        }
    }

    /// Push a new source packet into the block.
    ///
    /// Returns true if the block is full and ready for encoding.
    pub fn push(&mut self, application_data: Arc<ApplicationPacket>) -> bool {
        self.max_len = self.max_len.max(application_data.len());
        self.source_packets.push(application_data);
        if self.ready() {
            // The moment the last source packet is inserted, the 0th cycle starts ticking. TODO: i dont think this is entirely correct.
            self.cycle_start_time = Timestamp::now();
            true
        } else {
            false
        }
    }

    /// Encode a specific shard
    ///
    /// TODO: this is horrible performance.
    pub fn encode_shard(&self, idx: u8) -> ParityPacket {
        let parity_shard = self
            .encoder
            .encode_shard(idx, &self.source_packets, self.max_len);

        ParityPacket::new(
            &parity_shard,
            self.base_sequence_number,
            idx.into(),
            (self.k as u8).into(),
        )
    }

    /// Get all shard indices needed for a specific cycle
    pub fn cycle_shard_indices(&self, cycle: usize) -> Range<u8> {
        let end = self.np_prefix_sum[cycle];
        let start = if cycle == 0 {
            0
        } else {
            self.np_prefix_sum[cycle - 1]
        };
        start..end
    }

    pub fn ready(&self) -> bool {
        self.k == self.source_packets.len()
    }
}
