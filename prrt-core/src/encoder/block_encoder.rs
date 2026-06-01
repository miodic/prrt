use core::ops::Range;
use crate::{packet::{ParityPacket, SourcePacket}, types::{cache::ParityDatagram, SequenceNumber, Timestamp}};
use alloc::{sync::Arc, vec::Vec};

pub mod binary;
pub mod mds;
use mds::CauchyMdsBlockEncoder;

pub trait BlockEncoder: Send + Sync {
    fn encode_shard(&self, idx: u8, source_packets: &[Arc<SourcePacket>], max_len: usize, datagram: ParityDatagram) -> ParityDatagram;
}

#[derive(Debug)]
pub enum CodeBlockEncoder {
    Mds(CauchyMdsBlockEncoder),
}

impl CodeBlockEncoder {
    fn encode_shard(&self, idx: u8, source_packets: &[Arc<SourcePacket>], max_len: usize, datagram: ParityDatagram) -> ParityDatagram {
        match self {
            CodeBlockEncoder::Mds(encoder) => encoder.encode_shard(idx, source_packets, max_len, datagram),
        }
    }
}

#[derive(Debug)]
pub struct CodeBlock {
    pub k: usize,
    pub np: Vec<u8>,
    np_prefix_sum: Vec<u8>,
    source_packets: Vec<Arc<SourcePacket>>,
    pub max_len: usize,
    pub base_sequence_number: SequenceNumber,
    pub cycle_interval_us: u64,
    pub cycle_start_time: Timestamp,
    encoder: CodeBlockEncoder,
}

impl CodeBlock {
    pub fn new(k: usize, np: Vec<u8>, cycle_interval_us: u64, base_sequence_number: SequenceNumber, encoder: CodeBlockEncoder, now: Timestamp) -> Self {
        let np_prefix_sum: Vec<u8> = np.iter().scan(0u8, |sum, &x| { *sum += x; Some(*sum) }).collect();
        Self {
            k, np, np_prefix_sum,
            source_packets: Vec::with_capacity(k),
            max_len: 0,
            base_sequence_number,
            cycle_interval_us,
            cycle_start_time: now,
            encoder,
        }
    }

    pub fn push(&mut self, application_data: Arc<SourcePacket>, now: Timestamp) -> bool {
        self.max_len = self.max_len.max(application_data.datagram.len());
        self.source_packets.push(application_data);
        if self.ready() {
            self.cycle_start_time = now;
            true
        } else { false }
    }

    pub fn encode_shard(&self, idx: u8, datagram: ParityDatagram) -> ParityPacket {
        let virtual_len = self.max_len + 2; 
        let parity_datagram = self.encoder.encode_shard(idx, &self.source_packets, virtual_len, datagram);
        ParityPacket::new(parity_datagram, self.base_sequence_number, idx.into(), (self.k as u8).into())
    }

    pub fn cycle_shard_indices(&self, cycle: usize) -> Range<u8> {
        let end = self.np_prefix_sum[cycle];
        let start = if cycle == 0 { 0 } else { self.np_prefix_sum[cycle - 1] };
        start..end
    }

    pub fn ready(&self) -> bool { self.k == self.source_packets.len() }
}