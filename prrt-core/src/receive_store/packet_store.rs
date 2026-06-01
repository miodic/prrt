use alloc::{sync::Arc, vec, vec::Vec};
use crate::receive_store::block_decoder::BlockDecoder;
use core::sync::atomic::{self, AtomicU64};
use hashbrown::{HashMap, HashSet, hash_map::Entry};

use crate::{
    constants::INITIAL_PACKET_STORE_CAPACITY, packet::{ParityPacket, SourcePacket}, types::{
        IdentityHasherBuilder, SequenceNumber, SequenceNumberStore, Timestamp, sequence_number::SeqNInnerType,
    },
};

pub struct PacketStore {
    source_store: HashMap<SequenceNumber, Arc<SourcePacket>, IdentityHasherBuilder>, 
    block_store: HashMap<SequenceNumber, Vec<ParityPacket>, IdentityHasherBuilder>, 
    seq_to_block_base: HashMap<SequenceNumber, SequenceNumber, IdentityHasherBuilder>, 
    seq_store: SequenceNumberStore, 
    start: SequenceNumber,          
    end: SequenceNumber,            
    undelivered_count: Arc<AtomicU64>,
}

impl PacketStore {
    pub fn new(undelivered_count: Arc<AtomicU64>) -> Self {
        Self {
            source_store: HashMap::with_capacity_and_hasher(INITIAL_PACKET_STORE_CAPACITY, IdentityHasherBuilder),
            block_store: HashMap::with_capacity_and_hasher(INITIAL_PACKET_STORE_CAPACITY, IdentityHasherBuilder),
            seq_to_block_base: HashMap::with_capacity_and_hasher(INITIAL_PACKET_STORE_CAPACITY, IdentityHasherBuilder),
            seq_store: SequenceNumberStore::new(),
            start: 0.into(),
            end: 0.into(),
            undelivered_count,
        }
    }

    pub fn insert_source_packet(&mut self, packet: Arc<SourcePacket>) {
        let seq = packet.seq().unwrap();
        self.source_store.insert(seq, packet);
        if self.in_window(seq) {
            self.seq_store.set(seq.into());
        } else {
            self.seq_store.set(seq.into());
            self.end = seq.wrapping_add(1);
        }
    }

    pub fn has_source_packet(&self, sequence_number: SequenceNumber) -> bool {
        self.source_store.contains_key(&sequence_number)
    }

    pub fn get_end(&self) -> SequenceNumber { self.end }
    pub fn get_start(&self) -> SequenceNumber { self.start }

    pub fn insert_parity_packet(&mut self, parity_packet: ParityPacket) -> Option<BlockDecoder> {
        let base_sequence_number = parity_packet.base_sequence_number().unwrap();
        let k: u8 = parity_packet.block_k().unwrap().into();

        if base_sequence_number < self.start { return None; }

        let existing_seq: u32 = self.seq_store.count_ones_in_range(
            base_sequence_number.into(),
            base_sequence_number.wrapping_add(k as SeqNInnerType).into(),
        );
        let missing_seq = k as u32 - existing_seq;

        if missing_seq == 0 { return None; }

        let existing_par = match self.block_store.entry(base_sequence_number) {
            Entry::Occupied(mut occupied_entry) => {
                let parity_packets = occupied_entry.get_mut();
                parity_packets.push(parity_packet);
                parity_packets.len()
            }
            Entry::Vacant(vacant_entry) => {
                vacant_entry.insert(vec![parity_packet]);
                1
            }
        };

        if existing_par >= missing_seq as usize {
            let mut insert_result = false;
            let mut block_decoder = BlockDecoder::new(k.into());
            for i in 0..k {
                if let Some(sp) = self.source_store.get(&(base_sequence_number).wrapping_add(i as SeqNInnerType)) {
                    insert_result |= block_decoder.insert_source_packet(Arc::clone(sp), i as usize);
                }
            }
            if let Some(parity_packets) = self.block_store.remove(&base_sequence_number) {
                for par in parity_packets {
                    insert_result |= block_decoder.insert_parity_packet(par);
                }
            }

            self.seq_store.set_range(
                base_sequence_number.into(),
                base_sequence_number.wrapping_add(k as SeqNInnerType).into(),
            );

            if !insert_result { None } else { Some(block_decoder) }
        } else {
            None
        }
    }

    pub fn prune(&mut self, seq: SequenceNumber, now: Timestamp) {
        if !self.in_window(seq) {
            self.source_store.remove(&seq);
            return;
        }

        let mut veil = self.start;
        while veil != seq {
            if let Some(packet) = self.source_store.get(&veil) {
                if packet.deadline().unwrap().is_after(now) { break; }
            }
            veil.increment();
        }
        let start = self.start;
        self.start = veil;

        let total_in_range = start.forward_distance_to(veil) as u64;
        let delivered_in_range = self.seq_store.count_ones_in_range(start.into(), veil.into()) as u64;
        self.undelivered_count.fetch_add(total_in_range - delivered_in_range, atomic::Ordering::Relaxed);

        self.seq_store.clear_range(start.into(), veil.into());
        self.source_store.remove(&seq);

        let mut block_removal_idx_list: HashSet<SequenceNumber> = HashSet::new();
        if veil.inner() < start.inner() {
            for i in start.inner()..=SequenceNumber::MAX.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i)) {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
            for i in 0..veil.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i)) {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
        } else {
            for i in start.inner()..veil.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i)) {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
        }
        for base_seq in block_removal_idx_list {
            self.block_store.remove(&base_seq);
        }
    }

    fn in_window(&self, seq: SequenceNumber) -> bool {
        let distance_to_target = self.start.forward_distance_to(seq);
        let distance_to_end = self.start.forward_distance_to(self.end);
        distance_to_target < distance_to_end
    }

    pub fn remove_source_packet(&mut self, seq: SequenceNumber) -> Option<Arc<SourcePacket>> {
        self.source_store.remove(&seq)
    }
}