use std::{sync::Arc, thread::JoinHandle};

use rtrb::{Consumer, Producer};

use crate::{
    constants::{PRRT_DEADLINE_BUFFER, PRRT_TICK_DURATION, PRRT_TICK_DURATION_MICROS},
    decoder::packet_store::PacketStore,
    packet::{BitFlag, DataPacket, SourcePacket},
    threading::spawn_polling_thread,
    types::{
        LayeredTimeWheel, SequenceNumber, Timestamp, sequence_number::SeqNInnerType,
        timestamp::TimestampInnerType,
    },
};

mod block_decoder;
mod packet_store;

#[derive(Debug)]
enum SeqnOrPayload {
    SeqN(SequenceNumber),
    Payload(Vec<u8>),
}

pub struct Decoder {
    decoder_from_receiver: Consumer<DataPacket>,
    decoder_to_receiver: Producer<(SequenceNumber, u8)>,
    decoder_to_app: Producer<Vec<u8>>,
    timewheel: LayeredTimeWheel<SeqnOrPayload>,
    packet_store: PacketStore,
}

impl Decoder {
    pub fn new(
        decoder_from_receiver: Consumer<DataPacket>,
        decoder_to_receiver: Producer<(SequenceNumber, u8)>,
        decoder_to_app: Producer<Vec<u8>>,
    ) -> Self {
        Self {
            decoder_from_receiver,
            decoder_to_receiver,
            decoder_to_app,
            timewheel: LayeredTimeWheel::new(),
            packet_store: PacketStore::new(),
        }
    }

    fn forward_to_applicaton(&mut self, source_packet: SourcePacket) {
        match Arc::try_unwrap(source_packet.payload) {
            Ok(application_packet) => {
                // We took ownership -> forward the application payload.
                if let Err(_) = self.decoder_to_app.push(application_packet.payload()) {
                    eprintln!("WARN: decoder_to_app full, dropping packet");
                }
            }
            Err(shared_application_packet) => {
                // We simply clone as a fallback.
                if let Err(_) = self
                    .decoder_to_app
                    .push(shared_application_packet.payload_slice().to_vec())
                {
                    eprintln!("WARN: decoder_to_app full, dropping packet");
                }
            }
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-decoder", PRRT_TICK_DURATION, move || {
            // 1. Manage internal timewheel
            let expired = self.timewheel.advance().into_iter().flatten();
            for (_deadline, seqn_or_payload) in expired {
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
                    SeqnOrPayload::Payload(payload) => {
                        self.decoder_to_app.push(payload).unwrap();
                    }
                }
            }

            // 2. See if we received new packets
            while let Ok(dp) = self.decoder_from_receiver.pop() {
                match dp {
                    DataPacket::SourcePacket(mut source_packet) => {
                        // Process incoming source packet.
                        let desync: BitFlag = source_packet.desync().unwrap();
                        let asap: BitFlag = source_packet.asap().unwrap();
                        let seq = source_packet.seq().unwrap();
                        let mut deadline = source_packet.payload.deadline().unwrap()
                            - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType;

                        match (desync.is_set(), asap.is_set()) {
                            (true, _) => {
                                // Desync
                                // We cannot trust the deadline, meaning we fabricate one.
                                deadline = Timestamp::now()
                                    + PRRT_TICK_DURATION_MICROS as TimestampInnerType;
                                // update the deadline of this packet.
                                let mut application_packet =
                                    Arc::try_unwrap(source_packet.payload).unwrap();
                                application_packet.set_deadline(deadline).unwrap();
                                source_packet.payload = Arc::from(application_packet);
                                self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                                self.packet_store.insert_source_packet(source_packet);
                            }
                            (false, true) => {
                                // ASAP
                                // We clone the packet, and both insert it into the source store AND immediately forward it.
                                // This implies, that when the scheduled time comes for this packet, it gets ignored.
                                let cloned_source_packet = source_packet.clone();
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

                        if let Some(block_decoder) =
                            self.packet_store.insert_parity_packet(parity_packet)
                        {
                            // Decode
                            if let Ok(decoded) = block_decoder.decode() {
                                // 1. enqueue decoded packet into the timewheel.
                                decoded.into_iter().for_each(|(idx, application_packet)| {
                                    let sequence_number =
                                        base_sequence_number.wrapping_add(idx as SeqNInnerType);
                                    println!("Decoder decoded seq {sequence_number}");

                                    let deadline: Timestamp =
                                        application_packet.deadline().unwrap();
                                    let payload: Vec<u8> = application_packet.payload(); // This is a No-Op, since payload_start is 0 by construction.
                                    self.timewheel.insert(
                                        SeqnOrPayload::Payload(payload),
                                        deadline
                                            - PRRT_DEADLINE_BUFFER.as_micros()
                                                as TimestampInnerType,
                                    );
                                });
                                // 2. Tell receiver to ack the block.
                                self.decoder_to_receiver.push((base_sequence_number, k.into())).unwrap_or_else(|e| {
                                    eprintln!(
                                        "ERROR DECODER: decoder_to_receiver ring-buffer full, dropping block ack base-seq={base_sequence_number},k={k}  acknowledgement: {e}", 
                                    )
                                });
                            } else {
                                eprintln!("WARN: decoder failed");
                            }
                        };
                    }
                };
            }

            // We stop the thread if the sender dropped the channel. (propagate failure upwards)
            !self.decoder_from_receiver.is_abandoned()
        })
    }
}
