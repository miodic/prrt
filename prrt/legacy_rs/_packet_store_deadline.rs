/*
use std::collections::HashMap;

use gf_block_coder::decoder::BlockDecoder;

use super::sequence_number_store::LazySequenceNumberRangeStore;
use crate::{
    packet::{ParityPacket, SourcePacket, timestamp::Timestamp},
    types::SequenceNumber,
};

pub struct PacketStore {
    source_store: HashMap<u32, Vec<SourcePacket>>,
    block_store: HashMap<u32, Vec<ParityPacket>>,
    seq_range_store: LazySequenceNumberRangeStore,
    last_expired_sequence_number: Option<u32>,
}

impl PacketStore {
    pub fn new() -> Self {
        Self {
            source_store: HashMap::new(),
            block_store: HashMap::new(),
            seq_range_store: LazySequenceNumberRangeStore::new(),
            last_expired_sequence_number: None,
        }
    }

    pub fn contains_sequence_number(&self, seq: u32) -> bool {
        self.seq_range_store.contains(seq)
    }

    // Update the tracking of expired sequence numbers
    fn update_expired_sequence_number(&mut self, seq: u32, is_expired: bool) {
        if is_expired {
            match self.last_expired_sequence_number {
                None => {
                    self.last_expired_sequence_number = Some(seq);
                    self.prune_expired_entries();
                }
                Some(last_expired) if seq > last_expired => {
                    self.last_expired_sequence_number = Some(seq);
                    self.prune_expired_entries();
                }
                _ => {}
            }
        }
    }

    // Prune expired entries based on deadline
    pub fn prune_expired_entries(&mut self) {
        if let Some(last_expired) = self.last_expired_sequence_number {
            // Keep a buffer of 255 sequence numbers
            let prune_threshold = last_expired.wrapping_sub(255);
            self.clean(prune_threshold);
        }
    }

    /// insert a new source packet into the Packet store.
    ///
    /// assumption: the source packet has not yet been received.
    ///
    /// inserting a new packet prunes all packets in the sequence number store that have a deadline older than Timestap::now()
    pub fn insert_source_packet(&mut self, packet: SourcePacket) {
        let seq = packet.outer_packet_header.sequence_number;
        let now = Timestamp::now();

        self.update_expired_sequence_number(seq, false);

        self.source_store.entry(seq).or_default().push(packet);
        self.seq_range_store.insert(seq);
    }

    pub fn remove_source_packet(&mut self, seq: u32) -> Option<SourcePacket> {
        if let Some(vec) = self.source_store.get_mut(&seq) {
            let packet = vec.pop();
            if vec.is_empty() {
                self.source_store.remove(&seq);
            }
            packet
        } else {
            None
        }
    }

    pub fn insert_parity_packet(
        &mut self,
        parity_packet: ParityPacket,
    ) -> Option<(BlockDecoder, Vec<usize>)> {
        let base_sequence_number: SequenceNumber = parity_packet
            .parity_packet_header
            .base_sequence_number
            .into();
        let block_index = parity_packet.parity_packet_header.block_index;
        let k = parity_packet.parity_packet_header.k;
        let missing_seq: usize = self.missing_sequence_numbers_in_range(
            base_sequence_number,
            base_sequence_number + k as u32,
        );
        if missing_seq == 0 {
            return None;
        }

        let entry = self.block_store.entry(base_sequence_number).or_default();
        entry.push(parity_packet);

        let existing_par: usize = entry.len();

        // check if we can decode
        if existing_par >= missing_seq {
            // we can decode the block.
            let mut block_decoder = BlockDecoder::new(k.into());
            let mut open_positions: Vec<usize> = vec![];
            for i in 0..k {
                let tmp_src_packet: Option<SourcePacket> = self.remove_source_packet(
                    (base_sequence_number)
                        .wrapping_add(i as SequenceNumber)
                        .into(),
                );
                match tmp_src_packet {
                    Some(sp) => {
                        block_decoder.insert(i as usize, sp.internal_bytes());
                    }
                    None => {
                        open_positions.push(i as usize);
                    }
                }
            }

            for par in self.parity_packets(base_sequence_number).iter() {
                block_decoder.insert(
                    par.parity_packet_header.block_index as usize + k as usize,
                    par.internal_bytes().to_vec(),
                );
            }

            // force missing_seq to be 0 by filling the range.
            self.fill_seq_range(
                base_sequence_number,
                base_sequence_number + k as SequenceNumber,
            );

            Some((block_decoder, open_positions))
        } else {
            None
        }
    }

    pub fn missing_sequence_numbers_in_range(&self, start: u32, end: u32) -> usize {
        self.seq_range_store.missing_in_range(start..=end - 1)
    }

    pub fn fill_seq_range(&mut self, start: u32, end: u32) {
        self.seq_range_store.fill_range(start..=end - 1);
    }

    pub fn parity_packets(&mut self, seq: SequenceNumber) -> Vec<ParityPacket> {
        match self.block_store.remove(&seq) {
            Some(v) => v,
            None => vec![],
        }
    }

    // Improved clean method to handle sequence ranges better
    pub fn clean(&mut self, seq: u32) {
        // Remove source packets with sequence numbers < seq
        self.source_store.retain(|&k, _| k >= seq);

        // Remove parity packets with base sequence numbers < seq
        self.block_store.retain(|&k, _| k >= seq);

        // Clean sequence number ranges more efficiently
        /*
        let mut new_ranges = Vec::with_capacity(self.seq_range_store.ranges.len());

        for range in &self.seq_range_store.ranges {
            let start = *range.start();
            let end = *range.end();

            if end < seq {
                // Skip ranges entirely before threshold
                continue;
            } else if start < seq {
                // Adjust ranges that span the threshold
                new_ranges.push(seq..=end);
            } else {
                // Keep ranges entirely after threshold
                new_ranges.push(start..=end);
            }
        }

        self.seq_range_store.ranges = new_ranges;
         */
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gf_block_coder::{decoder::BlockDecoder, encoder::BlockEncoder};

    use super::*;

    #[test]
    fn test_packet_store() {
        // Application data
        let data = vec![
            vec![0u8],
            vec![1],
            vec![2],
            vec![3],
            vec![4],
            vec![5],
            vec![6],
            vec![7],
            vec![8],
            vec![9],
        ];
        // Generate Source Packets
        let mut src_packets = vec![];
        for i in 0..10 {
            let mut sp = SourcePacket::from_payload(
                &data[i],
                i as SequenceNumber,
                Duration::from_secs(1000),
            );
            sp.timstamp_now();
            src_packets.push(sp);
        }

        // Generate Parity Packets
        let mut block_encoder_1 = BlockEncoder::new(0);
        block_encoder_1.push(src_packets[0].clone().internal_bytes());
        block_encoder_1.push(src_packets[1].clone().internal_bytes());
        block_encoder_1.push(src_packets[2].clone().internal_bytes());
        block_encoder_1.push(src_packets[3].clone().internal_bytes());
        block_encoder_1.push(src_packets[4].clone().internal_bytes());
        let raw_parity_packets_1 = block_encoder_1.encode(4);
        let parity_packets_1 = vec![
            ParityPacket::new(&raw_parity_packets_1[0], 0, 0, 5),
            ParityPacket::new(&raw_parity_packets_1[1], 0, 1, 5),
            ParityPacket::new(&raw_parity_packets_1[2], 0, 2, 5),
            ParityPacket::new(&raw_parity_packets_1[3], 0, 3, 5),
        ];

        let mut block_encoder_2 = BlockEncoder::new(5);
        block_encoder_2.push(src_packets[5].clone().internal_bytes());
        block_encoder_2.push(src_packets[6].clone().internal_bytes());
        block_encoder_2.push(src_packets[7].clone().internal_bytes());
        block_encoder_2.push(src_packets[8].clone().internal_bytes());
        block_encoder_2.push(src_packets[9].clone().internal_bytes());
        let raw_parity_packets_2 = block_encoder_2.encode(4);
        let parity_packets_2 = vec![
            ParityPacket::new(&raw_parity_packets_2[0], 0, 0, 5),
            ParityPacket::new(&raw_parity_packets_2[1], 0, 1, 5),
            ParityPacket::new(&raw_parity_packets_2[2], 0, 2, 5),
            ParityPacket::new(&raw_parity_packets_2[3], 0, 3, 5),
        ];

        assert_eq!(data.len(), 10);
        assert_eq!(src_packets.len(), 10);
        assert_eq!(parity_packets_1.len(), 4);
        assert_eq!(parity_packets_2.len(), 4);

        // Create Packet Store
        let mut packet_store = PacketStore::new();
        assert!(packet_store.source_store.is_empty());
        assert!(packet_store.block_store.is_empty());
        for i in 0..10 {
            assert!(!packet_store.contains_sequence_number(i))
        }
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 10);

        // Insert src packet 1,2,4
        packet_store.insert_source_packet(src_packets[0].clone());
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 9);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 1), 0);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 1);
        assert_eq!(packet_store.source_store.len(), 1);
        assert!(packet_store.block_store.is_empty());
        assert!(packet_store.contains_sequence_number(0));

        packet_store.insert_source_packet(src_packets[1].clone());
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 8);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 3);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 2);
        assert!(packet_store.block_store.is_empty());
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));

        packet_store.insert_source_packet(src_packets[3].clone());
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 7);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 2);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 3);
        assert!(packet_store.block_store.is_empty());
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));
        assert!(packet_store.contains_sequence_number(3));

        // Insert par packet 2,3
        let one = packet_store.insert_parity_packet(parity_packets_1[1].clone());
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 7);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 2);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 3);
        assert_eq!(packet_store.block_store.len(), 1);
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));
        assert!(packet_store.contains_sequence_number(3));
        assert_eq!(packet_store.block_store.get(&0).unwrap().len(), 1);

        let two = packet_store.insert_parity_packet(parity_packets_1[2].clone());
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 7);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 2);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 3);
        assert_eq!(packet_store.block_store.len(), 1);
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));
        assert!(packet_store.contains_sequence_number(3));
        assert_eq!(packet_store.block_store.get(&0).unwrap().len(), 2);

        // Block 1 is now decodable, decode it.
        let mut block_decoder = BlockDecoder::new(5);
        let mut open_positions = vec![];
        for i in 0..5 {
            let tmp_src_packet: Option<SourcePacket> = packet_store.remove_source_packet(
                (0 as SequenceNumber)
                    .wrapping_add(i as SequenceNumber)
                    .into(),
            );
            match tmp_src_packet {
                Some(sp) => {
                    block_decoder.insert(i as usize, sp.internal_bytes());
                }
                None => {
                    open_positions.push(i);
                }
            }
        }

        for par in packet_store.parity_packets(0).iter() {
            block_decoder.insert(
                par.parity_packet_header.block_index as usize + 5,
                par.internal_bytes().to_vec(),
            );
        }
        let mut recovered_source_packets = block_decoder.decode().unwrap();
        //panic!("{:?}", recovered_source_packets);
        let _deadline = SourcePacket::strip_inner_header(&mut recovered_source_packets[0]).unwrap();
        let _deadline = SourcePacket::strip_inner_header(&mut recovered_source_packets[1]).unwrap();
        let _deadline = SourcePacket::strip_inner_header(&mut recovered_source_packets[2]).unwrap();
        let _deadline = SourcePacket::strip_inner_header(&mut recovered_source_packets[3]).unwrap();
        let _deadline = SourcePacket::strip_inner_header(&mut recovered_source_packets[4]).unwrap();

        // We can keep track of sequence numbers ourselfes with base_seq_number + idx of recovered_source_packets
        // Altough we only need deadlines from the inner header for the partial reordering function and delivery.
        assert_eq!(recovered_source_packets[0][0], 0);
        assert_eq!(recovered_source_packets[1][0], 1);
        assert_eq!(recovered_source_packets[2][0], 2);
        assert_eq!(recovered_source_packets[3][0], 3);
        assert_eq!(recovered_source_packets[4][0], 4);
        assert_eq!(recovered_source_packets[0].len(), 1);
        assert_eq!(recovered_source_packets[1].len(), 1);
        assert_eq!(recovered_source_packets[2].len(), 1);
        assert_eq!(recovered_source_packets[3].len(), 1);
        assert_eq!(recovered_source_packets[4].len(), 1);

        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 7);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 2);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 0);
        assert_eq!(packet_store.block_store.len(), 0);
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));
        assert!(!packet_store.contains_sequence_number(2));
        assert!(packet_store.contains_sequence_number(3));
        assert!(!packet_store.contains_sequence_number(4));
        assert!(packet_store.block_store.get(&0).is_none());
        assert!(packet_store.block_store.is_empty());

        // force missing_seq to be 0 by filling the range.
        packet_store.fill_seq_range(0, 5);

        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 5);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 0);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 0);
        assert_eq!(packet_store.source_store.len(), 0);
        assert_eq!(packet_store.block_store.len(), 0);
        assert!(packet_store.contains_sequence_number(0));
        assert!(packet_store.contains_sequence_number(1));
        assert!(packet_store.contains_sequence_number(2));
        assert!(packet_store.contains_sequence_number(3));
        assert!(packet_store.contains_sequence_number(4));
        assert!(!packet_store.contains_sequence_number(5));
        assert!(packet_store.block_store.get(&0).is_none());
        assert!(packet_store.block_store.is_empty());

        packet_store.clean(5);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 10), 10);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 5), 5);
        assert_eq!(packet_store.missing_sequence_numbers_in_range(0, 2), 2);
        assert_eq!(packet_store.source_store.len(), 0);
        assert_eq!(packet_store.block_store.len(), 0);
        assert!(!packet_store.contains_sequence_number(0));
        assert!(!packet_store.contains_sequence_number(1));
        assert!(!packet_store.contains_sequence_number(2));
        assert!(!packet_store.contains_sequence_number(3));
        assert!(!packet_store.contains_sequence_number(4));
        assert!(!packet_store.contains_sequence_number(5));
        assert!(packet_store.block_store.get(&0).is_none());
        assert!(packet_store.block_store.is_empty());
    }
}
 */
