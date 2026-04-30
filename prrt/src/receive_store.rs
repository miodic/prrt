use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

use crate::{
    constants::{
        PRRT_DEADLINE_BUFFER, PRRT_TICK_DURATION, PRRT_TICK_DURATION_MICROS,
        TRACE_BUFFER_SIZE_PARITY_MESSAGES, TRACE_BUFFER_SIZE_POLLING,
        TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    },
    impl_tracer,
    packet::{BitFlag, DataPacket, SourcePacket, application::ApplicationPacket},
    receive_store::{block_decoder::BlockDecoder, packet_store::PacketStore},
    threading::spawn_thread_with_timer,
    types::{
        LayeredTimeWheel, ProtocolTime, SequenceNumber, Timestamp, sequence_number::SeqNInnerType,
        timestamp::TimestampInnerType,
    },
};

pub(crate) mod block_decoder;
mod packet_store;

impl_tracer!(ReceiveStoreTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    source_packet_received: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    source_packet_delivered: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    parity_packet_received: (u64, SequenceNumber, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES, // ts, base_seqn, k
    timewheel_advance_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    timewheel_advance_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    receive_store_to_app_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    receive_store_to_receiver_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
});

#[derive(Debug)]
enum SeqnOrPayload {
    SeqN(SequenceNumber),
    Payload((Vec<u8>, SequenceNumber)),
}

pub struct Decoder {
    receive_store_from_receiver: Consumer<DataPacket>,
    receive_store_to_receiver: Producer<(SequenceNumber, u8)>,
    receive_store_to_app: Producer<Vec<u8>>,
    receive_store_to_decoder: Producer<(BlockDecoder, SequenceNumber, u8)>,
    receive_store_from_decoder: Consumer<(Vec<(usize, ApplicationPacket)>, SequenceNumber, u8)>,
    timewheel: LayeredTimeWheel<SeqnOrPayload>,
    packet_store: PacketStore,

    tracing: ReceiveStoreTracing,
}

impl Decoder {
    pub fn new(
        receive_store_from_receiver: Consumer<DataPacket>,
        receive_store_to_receiver: Producer<(SequenceNumber, u8)>,
        receive_store_to_app: Producer<Vec<u8>>,
        receive_store_to_decoder: Producer<(BlockDecoder, SequenceNumber, u8)>,
        receive_store_from_decoder: Consumer<(Vec<(usize, ApplicationPacket)>, SequenceNumber, u8)>,
        undelivered_count: Arc<AtomicU64>,
    ) -> Self {
        Self {
            receive_store_from_receiver,
            receive_store_to_receiver,
            receive_store_to_app,
            receive_store_to_decoder,
            receive_store_from_decoder,
            timewheel: LayeredTimeWheel::new(),
            packet_store: PacketStore::new(undelivered_count),

            tracing: ReceiveStoreTracing::new("PRRT-receive_store"),
        }
    }

    fn forward_to_applicaton(&mut self, source_packet: SourcePacket) {
        let source_seqn = source_packet.seq().unwrap();
        match Arc::try_unwrap(source_packet.payload) {
            Ok(application_packet) => {
                // We took ownership -> forward the application payload.
                if self
                    .receive_store_to_app
                    .push(application_packet.payload())
                    .is_err()
                {
                    self.tracing
                        .receive_store_to_app_drops
                        .record((ProtocolTime::now_raw_nanos(), source_seqn));
                } else {
                    self.tracing
                        .source_packet_delivered
                        .record((ProtocolTime::now_raw_nanos(), source_seqn));
                }
            }
            Err(shared_application_packet) => {
                // We simply clone as a fallback.
                if self
                    .receive_store_to_app
                    .push(shared_application_packet.payload_slice().to_vec())
                    .is_err()
                {
                    self.tracing
                        .receive_store_to_app_drops
                        .record((ProtocolTime::now_raw_nanos(), source_seqn));
                } else {
                    self.tracing
                        .source_packet_delivered
                        .record((ProtocolTime::now_raw_nanos(), source_seqn));
                }
            }
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        // 1. Manage internal timewheel
        self.tracing
            .timewheel_advance_start
            .record(ProtocolTime::now_raw_nanos());
        let expired = self.timewheel.advance().into_iter().flatten();
        self.tracing
            .timewheel_advance_end
            .record(ProtocolTime::now_raw_nanos());

        for (deadline, seqn_or_payload) in expired {
            // Drop packets that are too late to be useful
            let now = Timestamp::now();
            if now > deadline + PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType {
                match &seqn_or_payload {
                    SeqnOrPayload::SeqN(seq) => {
                        self.tracing
                            .receive_store_to_app_drops
                            .record((ProtocolTime::now_raw_nanos(), *seq));
                        // Also remove from store to clean up
                        self.packet_store.remove_source_packet(*seq);
                    }
                    SeqnOrPayload::Payload((_, seq)) => {
                        self.tracing
                            .receive_store_to_app_drops
                            .record((ProtocolTime::now_raw_nanos(), *seq));
                    }
                }
                continue;
            }
            match seqn_or_payload {
                SeqnOrPayload::SeqN(sequence_number) => {
                    if let Some(source_packet) =
                        self.packet_store.remove_source_packet(sequence_number)
                    {
                        // Only clean up if we can trust the deadline.
                        if !source_packet.desync().unwrap().is_set() {
                            self.packet_store.prune(source_packet.seq().unwrap());
                        }
                        // Only deliver if we havent done so yet. (ASAP already sent cloned source immediately)
                        if !source_packet.asap().unwrap().is_set() {
                            self.forward_to_applicaton(source_packet);
                        }
                    }
                }
                SeqnOrPayload::Payload((payload, sequence_number)) => {
                    if self.receive_store_to_app.push(payload).is_err() {
                        self.tracing
                            .receive_store_to_app_drops
                            .record((ProtocolTime::now_raw_nanos(), sequence_number));
                    } else {
                        self.tracing
                            .source_packet_delivered
                            .record((ProtocolTime::now_raw_nanos(), sequence_number));
                    }
                }
            }
        }

        // 2. See if we received new packets
        while let Ok(dp) = self.receive_store_from_receiver.pop() {
            match dp {
                DataPacket::SourcePacket(mut source_packet) => {
                    // Process incoming source packet.
                    let desync: BitFlag = source_packet.desync().unwrap();
                    let asap: BitFlag = source_packet.asap().unwrap();
                    let seq = source_packet.seq().unwrap();
                    let mut deadline = source_packet.payload.deadline().unwrap()
                        - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType;

                    self.tracing
                        .source_packet_received
                        .record((ProtocolTime::now_raw_nanos(), seq));

                    match (desync.is_set(), asap.is_set()) {
                        (true, _) => {
                            // Desync
                            // We cannot trust the deadline, meaning we fabricate one.
                            let cloned_source_packet = source_packet.clone();
                            self.tracing
                                .source_packet_delivered
                                .record((ProtocolTime::now_raw_nanos(), seq));
                            self.forward_to_applicaton(cloned_source_packet);

                            // Mark as ASAP so the timewheel expiry won't deliver it again
                            source_packet.set_asap(BitFlag { value: 1 }).unwrap();

                            // Still insert into timewheel/store for FEC purposes with fabricated deadline
                            deadline =
                                Timestamp::now() + PRRT_TICK_DURATION_MICROS as TimestampInnerType;
                            self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                        (false, true) => {
                            // ASAP
                            // We clone the packet, and both insert it into the source store AND immediately forward it.
                            // This implies, that when the scheduled time comes for this packet, it gets ignored.
                            let cloned_source_packet = source_packet.clone();
                            self.tracing
                                .source_packet_delivered
                                .record((ProtocolTime::now_raw_nanos(), seq));
                            self.forward_to_applicaton(cloned_source_packet);

                            self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                        (false, false) => {
                            // default.
                            // insert into stores
                            self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                            self.packet_store.insert_source_packet(source_packet);
                        }
                    };
                }
                DataPacket::ParityPacket(parity_packet) => {
                    // Process new parity packet.
                    let base_sequence_number = parity_packet.base_sequence_number().unwrap();
                    let k: u8 = parity_packet.block_k().unwrap().into();

                    self.tracing.parity_packet_received.record((
                        ProtocolTime::now_raw_nanos(),
                        base_sequence_number,
                        k,
                    ));

                    if let Some(block_decoder) =
                        self.packet_store.insert_parity_packet(parity_packet)
                    {
                        // Send Decoding job
                        let _ = self.receive_store_to_decoder.push((
                            block_decoder,
                            base_sequence_number,
                            k,
                        ));
                    };
                }
            };
        }

        while let Ok((decoded, base_sequence_number, k)) = self.receive_store_from_decoder.pop() {
            // 1. enqueue decoded packet into the timewheel.
            decoded.into_iter().for_each(|(idx, application_packet)| {
                let sequence_number = base_sequence_number.wrapping_add(idx as SeqNInnerType);

                // Skip if this packet was already received directly (avoid duplicates)
                if self.packet_store.has_source_packet(sequence_number) {
                    return;
                }

                let deadline: Timestamp = application_packet.deadline().unwrap();
                let payload: Vec<u8> = application_packet.payload();
                self.timewheel.insert(
                    SeqnOrPayload::Payload((payload, sequence_number)),
                    deadline - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType,
                );
            });
            // 2. Tell receiver to ack the block.
            self.receive_store_to_receiver
                .push((base_sequence_number, k))
                .unwrap_or_else(|_e| {
                    self.tracing
                        .receive_store_to_receiver_drops
                        .record((ProtocolTime::now_raw_nanos(), base_sequence_number));
                });
        }

        // 3. If any of the channels is abandoned, terminate the socket.
        if self.receive_store_from_receiver.is_abandoned()
            || self.receive_store_to_app.is_abandoned()
            || self.receive_store_to_receiver.is_abandoned()
        {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<ReceiveStoreTracing> {
        spawn_thread_with_timer("PRRT-receive_store", PRRT_TICK_DURATION, move |timer| {
            // Main polling loop - controlled by Receive store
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
