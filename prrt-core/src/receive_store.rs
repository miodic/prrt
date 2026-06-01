extern crate alloc;

pub mod block_decoder;
pub mod packet_store;

use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::AtomicU64;

use crate::{
    constants::{EXPECTED_PACKETS_PER_TICK, PRRT_DEADLINE_BUFFER, PRRT_TICK_DURATION_MICROS},
    packet::{DataPacket, SourcePacket},
    receive_store::{block_decoder::BlockDecoder, packet_store::PacketStore},
    types::{
        LayeredTimeWheel, SequenceNumber, Timestamp, sequence_number::SeqNInnerType, 
        time_wheel::{TimeWheelTracer, TimeWheelTracingData}, timestamp::TimestampInnerType
    },
};

#[derive(Debug)]
pub enum SeqnOrPayload {
    SeqN(SequenceNumber),
    SeqNPruneOnly(SequenceNumber),
    Payload(Arc<SourcePacket>),
}

pub struct ReceiveStoreOutbox {
    pub app_deliveries: Vec<Arc<SourcePacket>>,
    pub receiver_acks: Vec<(SequenceNumber, u8)>,
    pub decoder_jobs: Vec<(BlockDecoder, SequenceNumber, u8)>,
}

impl ReceiveStoreOutbox {
    pub fn new() -> Self {
        Self {
            app_deliveries: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            receiver_acks: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            decoder_jobs: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.app_deliveries.clear();
        self.receiver_acks.clear();
        self.decoder_jobs.clear();
    }
}

pub struct ReceiveStoreTracingOutbox {
    pub source_received: Vec<(u64, SequenceNumber)>,
    pub source_delivered: Vec<(u64, SequenceNumber)>,
    pub parity_received: Vec<(u64, SequenceNumber, u8)>,
    pub time_wheel: TimeWheelTracingData,
}

impl ReceiveStoreTracingOutbox {
    pub fn new() -> Self {
        Self {
            source_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            source_delivered: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            parity_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            time_wheel: TimeWheelTracingData::new(),
        }
    }

    pub fn clear(&mut self) {
        self.source_received.clear();
        self.source_delivered.clear();
        self.parity_received.clear();
        self.time_wheel.clear();
    }
}

pub trait ReceiveStoreTracingRecorder: TimeWheelTracer {
    fn record_source_packet_received(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_source_packet_delivered(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_parity_packet_received(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8) {}
}

impl ReceiveStoreTracingRecorder for () {}

pub struct ReceiveStoreCore {
    timewheel: LayeredTimeWheel<SeqnOrPayload>,
    packet_store: PacketStore,
}

impl ReceiveStoreCore {
    pub fn new(now: Timestamp, undelivered_count: Arc<AtomicU64>) -> Self {
        Self {
            timewheel: LayeredTimeWheel::new(now),
            packet_store: PacketStore::new(undelivered_count),
        }
    }

    fn forward_to_application(&mut self, source_packet: Arc<SourcePacket>, outbox: &mut ReceiveStoreOutbox) {
        outbox.app_deliveries.push(source_packet);
    }

    pub fn process_network_packets(
        &mut self,
        messages: impl Iterator<Item = DataPacket>,
        now_raw_nanos: u64,
        now_timestamp: Timestamp,
        outbox: &mut ReceiveStoreOutbox,
        tracing: &mut impl ReceiveStoreTracingRecorder,
    ) {
        for dp in messages {
            match dp {
                DataPacket::SourcePacket(source_packet) => {
                    let desync = source_packet.desync().unwrap();
                    let asap = source_packet.asap().unwrap();
                    let seq = source_packet.seq().unwrap();
                    
                    let deadline = source_packet.deadline().unwrap() - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType;
                    tracing.record_source_packet_received(now_raw_nanos, seq);

                    match (desync.is_set(), asap.is_set()) {
                        (true, _) => {
                            self.forward_to_application(Arc::clone(&source_packet), outbox);
                            let prune_deadline = now_timestamp + PRRT_TICK_DURATION_MICROS as TimestampInnerType;
                            self.timewheel.insert(SeqnOrPayload::SeqNPruneOnly(seq), prune_deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                        (false, true) => {
                            self.forward_to_application(Arc::clone(&source_packet), outbox);
                            self.timewheel.insert(SeqnOrPayload::SeqNPruneOnly(seq), deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                        (false, false) => {
                            self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                    };
                }
                DataPacket::ParityPacket(parity_packet) => {
                    let base_sequence_number = parity_packet.base_sequence_number().unwrap();
                    let k: u8 = parity_packet.block_k().unwrap().into();
                    tracing.record_parity_packet_received(now_raw_nanos, base_sequence_number, k);

                    if let Some(block_decoder) = self.packet_store.insert_parity_packet(parity_packet) {
                        outbox.decoder_jobs.push((block_decoder, base_sequence_number, k));
                    };
                }
            }
        }
    }

    pub fn process_decoder_messages_with_outbox(
        &mut self,
        messages: impl Iterator<Item = (Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
        outbox: &mut ReceiveStoreOutbox,
    ) {
        for (decoded, base_sequence_number, k) in messages {
            decoded.into_iter().for_each(|(idx, mut source_packet)| {
                let sequence_number = base_sequence_number.wrapping_add(idx as SeqNInnerType);
                if self.packet_store.has_source_packet(sequence_number) { return; }
                source_packet.set_packet_type(crate::packet::PacketType::Source).unwrap();
                source_packet.set_seq(sequence_number).unwrap();
                source_packet.set_desync(crate::packet::BitFlag::ZERO).unwrap();
                source_packet.set_asap(crate::packet::BitFlag::ZERO).unwrap();

                let deadline = source_packet.deadline().unwrap();
                self.timewheel.insert(
                    SeqnOrPayload::Payload(Arc::new(source_packet)),
                    deadline - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType,
                );
            });
            outbox.receiver_acks.push((base_sequence_number, k));
        }
    }

    pub fn tick(&mut self, now_timestamp: Timestamp, outbox: &mut ReceiveStoreOutbox, tracing: &mut impl ReceiveStoreTracingRecorder) {
        let expired = self.timewheel.advance(now_timestamp, tracing).into_iter().flatten();

        for (deadline, seqn_or_payload) in expired {
            if now_timestamp > deadline + PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType {
                match &seqn_or_payload {
                    SeqnOrPayload::SeqN(seq) | SeqnOrPayload::SeqNPruneOnly(seq) => {
                        self.packet_store.remove_source_packet(*seq);
                    }
                    SeqnOrPayload::Payload(_) => {}
                }
                continue; 
            }

            match seqn_or_payload {
                SeqnOrPayload::SeqN(sequence_number) => {
                    if let Some(source_packet) = self.packet_store.remove_source_packet(sequence_number) {
                        if !source_packet.desync().unwrap().is_set() {
                            self.packet_store.prune(source_packet.seq().unwrap(), now_timestamp);
                        }
                        self.forward_to_application(source_packet, outbox);
                    }
                }
                SeqnOrPayload::SeqNPruneOnly(sequence_number) => {
                    if let Some(source_packet) = self.packet_store.remove_source_packet(sequence_number) {
                        if !source_packet.desync().unwrap().is_set() {
                            self.packet_store.prune(source_packet.seq().unwrap(), now_timestamp);
                        }
                    }
                }
                SeqnOrPayload::Payload(payload) => {
                    outbox.app_deliveries.push(payload);
                }
            }
        }
    }
}