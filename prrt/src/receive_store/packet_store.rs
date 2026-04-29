use crate::receive_store::block_decoder::BlockDecoder;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{self, AtomicU64},
    },
};

use crate::{
    constants::INITIAL_PACKET_STORE_CAPACITY,
    packet::{ParityPacket, SourcePacket},
    types::{
        IdentityHasherBuilder, SequenceNumber, SequenceNumberStore, Timestamp,
        sequence_number::SeqNInnerType,
    },
};

/// PS
///
/// I made the choice to optimize RI, especially in low-erasure scenarios, at the cost of additional book keeping in the PacketStore.
/// Source packets do not contain base_seq_offset or block_length (=n). This reduces header overhead.
/// Parity packets contain this information, which means we need to collect the source packets in the specifified base_seq + k range once the first parity packet arrives.
/// Additionally, when a source packet arrives, we need to check if it belongs to an active block.
///
/// Overall, memory will be dominated by the packet stores (source+block).
///
/// TODO: it sounds more and more like including k, block_offset inside each source packet is worth it.
///     - This allows proactive purging of Arc<SourcePacket> in this Store, which makes delivery very smooth as it no longer needs to access PacketStore at all.
///         - simply look at reference count of its own Arc, if its 1 -> own -> deliver, else clone and deliver.
///     - we no longer need to maintain seq_to_block_base, as each source packet knows its sequence number base
///     - Downside: +2 (or 4) byte to source packet headers.
///     - Thing is: biggest bottleneck is coding. <-- adding the headers does not generally result in performance gain.
///         - Thus its not worth adding the headers.
pub struct PacketStore {
    source_store: HashMap<SequenceNumber, SourcePacket, IdentityHasherBuilder>, // SequenceNumber -> SourcePacket
    block_store: HashMap<SequenceNumber, Vec<ParityPacket>, IdentityHasherBuilder>, // BaseSequenceNumber -> Parity Packets
    seq_to_block_base: HashMap<SequenceNumber, SequenceNumber, IdentityHasherBuilder>, // SequenceNumber -> BaseSequenceNumber
    seq_store: SequenceNumberStore, // WrappingBitArray
    start: SequenceNumber,          // oldest active SequenceNumber
    end: SequenceNumber,            // points to newest+1 SequenceNumber
    undelivered_count: Arc<AtomicU64>,
}

impl PacketStore {
    pub fn new(undelivered_count: Arc<AtomicU64>) -> Self {
        Self {
            source_store: HashMap::with_capacity_and_hasher(
                INITIAL_PACKET_STORE_CAPACITY,
                IdentityHasherBuilder,
            ),
            block_store: HashMap::with_capacity_and_hasher(
                INITIAL_PACKET_STORE_CAPACITY,
                IdentityHasherBuilder,
            ),
            seq_to_block_base: HashMap::with_capacity_and_hasher(
                INITIAL_PACKET_STORE_CAPACITY,
                IdentityHasherBuilder,
            ),
            seq_store: SequenceNumberStore::new(),
            start: 0.into(),
            end: 0.into(),
            undelivered_count,
        }
    }

    /// Insert a source packet into the Packet store
    ///
    /// Invariants
    ///
    /// Condition: no duplicate inserts.
    pub fn insert_source_packet(&mut self, packet: SourcePacket) {
        let seq: SequenceNumber = packet.seq().unwrap();

        // insert source packet into packet state (source_store+seq_range_store)
        let is_new_entry = self.source_store.insert(seq, packet).is_none();
        debug_assert!(is_new_entry); // Overwriting shouldnt happen due to dupe removal at higher level.

        if self.in_window(seq) {
            // dont advance start, its inside the range.
            self.seq_store.set(seq.into());
        } else {
            // 1. set seq
            self.seq_store.set(seq.into());
            // 2. update end
            self.end = seq.wrapping_add(1);
        }
    }

    pub fn has_source_packet(&self, sequence_number: SequenceNumber) -> bool {
        self.source_store.contains_key(&sequence_number)
    }

    pub fn get_end(&self) -> SequenceNumber {
        self.end
    }

    pub fn get_start(&self) -> SequenceNumber {
        self.start
    }

    pub fn insert_parity_packet(&mut self, parity_packet: ParityPacket) -> Option<BlockDecoder> {
        // Get block information
        let base_sequence_number: SequenceNumber = parity_packet.base_sequence_number().unwrap();
        let _block_index: u8 = parity_packet.block_index().unwrap().into();
        let k: u8 = parity_packet.block_k().unwrap().into();

        // Deadline of the first packet already expired and send off, ignoring parity.
        if base_sequence_number < self.start {
            return None;
        }

        // Count how many sequence numbers are currently missing for this block.
        let existing_seq: u32 = self.seq_store.count_ones_in_range(
            base_sequence_number.into(),
            base_sequence_number.wrapping_add(k as SeqNInnerType).into(),
        );
        let missing_seq = k as u32 - existing_seq;

        // If the block is complete without inserting this parity packet, we are done and dont need another parity packet.
        if missing_seq == 0 {
            return None;
        }

        let existing_par = match self.block_store.entry(base_sequence_number) {
            std::collections::hash_map::Entry::Occupied(mut occupied_entry) => {
                let parity_packets = occupied_entry.get_mut();
                // TODO: maybe check for duplicate parity packets, better yet, instead of a Vec, make this a block_decoder instance.
                // TODO: a block_decoder instance can also easier enforce that all parity packet must have the same length.
                parity_packets.push(parity_packet);
                parity_packets.len()
            }
            std::collections::hash_map::Entry::Vacant(vacant_entry) => {
                vacant_entry.insert(vec![parity_packet]);
                1
            }
        };

        // check if we can decode
        if existing_par >= missing_seq as usize {
            let mut insert_result = false;
            // we can decode the block.
            let mut block_decoder = BlockDecoder::new(k.into());
            for i in 0..k {
                let tmp_src_packet: Option<&SourcePacket> = self
                    .source_store
                    .get(&(base_sequence_number).wrapping_add(i as SeqNInnerType));
                if let Some(sp) = tmp_src_packet {
                    insert_result |=
                        block_decoder.insert_source_packet(sp.application_packet(), i as usize);
                }
            }
            if let Some(parity_packets) = self.block_store.remove(&base_sequence_number) {
                for par in parity_packets {
                    insert_result |= block_decoder.insert_parity_packet(par);
                }
            }

            // force missing_seq to be 0 by filling the range.
            self.seq_store.set_range(
                base_sequence_number.into(),
                base_sequence_number.wrapping_add(k as SeqNInnerType).into(),
            );

            if !insert_result {
                /* TODO: this is harmless, happens due to time-sync side-effects, can be ignored.
                eprintln!(
                    "PACKETSTORE: ERROR: created block that is not decodable!!! base_sequence_number={}. If this occurs multiple times in the trace, investigate it. I suspect this to be timing related, occured when my schedule cycle duration mismatches RTT, meaning this is allowed to fail.",
                    base_sequence_number
                ); */
                None
            } else {
                Some(block_decoder)
            }
        } else {
            None
        }
    }

    pub fn _contains(&self, seq: SequenceNumber) -> bool {
        if self.in_window(seq) {
            self.seq_store.get(seq.into())
        } else {
            false
        }
    }

    /// This function implements clean-up of the store for this sequence number.
    ///
    /// Its a bit complicated.
    /// We have 3 points that are relevant
    /// 1. `start` is the lowest, previously still alive sequence number.
    /// 2. `veil` should be the oldest, currently still alive sequence number.
    /// 3. `seq` is the sequence number that we are delivering to the application.
    ///
    /// Generally, we assume that start <= veil <= seq.
    /// Furthermore, we expect veil - start to be smaller than seq-veil.
    /// This means, we iterate from start -> seq, and define veil as the first sequence number that is alive.
    ///
    /// To ensure this works, we need to feed recovered source packets back into the source store.
    /// Furthermore, we need to introduce a safeguard, since dead packets can still be used to reconstruct a live one.
    /// This safeguard is a negative offset to veil and is either 2^8 or 2^16, depending on whether GF(2^8) or GF(2^16) is used.
    ///
    /// Invariants
    ///
    /// Condition: prune gets called for every source packet that is being delivered.
    /// Condition: seq_store must be densly populated.
    ///     - Decoded Parity Packets insert decoded source packets into source_store.
    ///
    pub fn prune(&mut self, seq: SequenceNumber) {
        // HashMaps use identity hasher -> linear bucket layout -> iteration is fast.
        // This also gets called very frequently -> low iteration lengths on average.

        if !self.in_window(seq) {
            // I think this is impossible, still we gotta try removing it to avoid buffer accumulation.
            self.source_store.remove(&seq);
            return;
        }

        // Figure out what the oldest, alive packet (=veil) is.
        let mut veil: SequenceNumber = self.start;
        let now: Timestamp = Timestamp::now();
        while veil != seq {
            // if veil is alive -> break.
            if let Some(packet) = self.source_store.get(&veil)
                && packet.payload.deadline().unwrap().is_after(now)
            {
                break;
            }

            veil.increment();
        }
        // This is to ensure dead packets can be used to reconstruct alive ones.
        let start: SequenceNumber = self.start;
        self.start = veil;

        // Calculate undelivered packets before clearing
        let total_in_range = start.forward_distance_to(veil) as u64;
        let delivered_in_range = self
            .seq_store
            .count_ones_in_range(start.into(), veil.into()) as u64;
        self.undelivered_count.fetch_add(
            total_in_range - delivered_in_range,
            atomic::Ordering::Relaxed,
        );

        // cleaning up seq_store, this is a bulk operation.
        self.seq_store.clear_range(start.into(), veil.into());
        // clean up source packet
        // this will be called for every source packet in the store -> no need to iterate.
        self.source_store.remove(&seq);

        // Clean up parity, the loops are O(1/(1-p_e)) ~ O(1).
        let mut block_removal_idx_list: HashSet<SequenceNumber> = HashSet::new();
        if veil.inner() < start.inner() {
            // We are wrapping.
            // 1. iterate [start, max]
            for i in start.inner()..=SequenceNumber::MAX.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i))
                {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
            // 2. iterate [0, veil)
            for i in 0..veil.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i))
                {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
        } else {
            // We are not wrapping, iterate [start, veil)
            for i in start.inner()..veil.inner() {
                if let Some(block_base_seq) = self.seq_to_block_base.remove(&SequenceNumber::new(i))
                {
                    block_removal_idx_list.insert(block_base_seq);
                }
            }
        }
        // Remove all observed blocks from the block store.
        for base_seq in block_removal_idx_list {
            self.block_store.remove(&base_seq);
        }
    }

    fn in_window(&self, seq: SequenceNumber) -> bool {
        let distance_to_target = self.start.forward_distance_to(seq);
        let distance_to_end = self.start.forward_distance_to(self.end);
        distance_to_target < distance_to_end
    }

    pub fn remove_source_packet(&mut self, seq: SequenceNumber) -> Option<SourcePacket> {
        //self.seq_store.clear(seq.into());
        self.source_store.remove(&seq)
    }
}
