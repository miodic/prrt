use std::{
    
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

use crate::{
    constants::{DECODER_POLLING_INTERVAL, PRRT_DEADLINE_BUFFER},
    decoder::packet_store::PacketStore, packet::{ DataPacket, SourcePacket},
    threading::spawn_polling_thread,
    types::{sequence_number::SeqNInnerType, timestamp::TimestampInnerType, LayeredTimeWheel, SequenceNumber}
};


mod packet_store;

#[derive(Debug)]
enum SeqnOrPayload {
    SeqN(SequenceNumber),
    Payload(Vec<u8>)
}

pub struct Decoder {
    decoder_from_receiver: Consumer<DataPacket>,
    decoder_to_receiver: Producer<SequenceNumber>,
    decoder_to_app: Producer<Vec<u8>>,
    timewheel: LayeredTimeWheel<SeqnOrPayload>,
    packet_store: PacketStore,
}

impl Decoder {
    pub fn new(decoder_from_receiver: Consumer<DataPacket>, decoder_to_receiver: Producer<SequenceNumber>, decoder_to_app: Producer<Vec<u8>>) -> Self {
        Self {
            decoder_from_receiver,
            decoder_to_receiver,
            decoder_to_app,
            timewheel: LayeredTimeWheel::new(),
            packet_store: PacketStore::new(),
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-decoder", DECODER_POLLING_INTERVAL, move || {
            // 1. Manage internal timewheel
            let expired = self.timewheel.advance().into_iter().flatten();
            for (_deadline, seqn_or_payload) in expired {
                match seqn_or_payload {
                    SeqnOrPayload::SeqN(sequence_number) => {
                        if let Some(sp) = self.packet_store.remove_source_packet(sequence_number) {
                            self.packet_store.prune(sp.seq().unwrap());
                            self.decoder_to_app.push(sp.payload()).unwrap();
                        }
                    },
                    SeqnOrPayload::Payload(payload) => {
                        self.decoder_to_app.push(payload).unwrap();
                    },
                }                
            }

            // 2. See if we received new packets
            while let Ok(dp) = self.decoder_from_receiver.pop() {
                match dp {
                    DataPacket::SourcePacket(source_packet) => {
                        // Process new source packet.
                        // extract relevant fields
                        let seq = source_packet.seq().unwrap();
                        let deadline = source_packet.deadline().unwrap() - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType;
                        println!("Decoder received source packet with seq={seq}");


                        // insert into stores
                        self.timewheel.insert(SeqnOrPayload::SeqN(seq), deadline);
                        self.packet_store.insert_source_packet(source_packet);
                    },
                    DataPacket::ParityPacket(parity_packet) => {
                        // Process new parity packet.
                        let base_sequence_number = parity_packet.base_sequence_number().unwrap();

                        if let Some((block_decoder, open_positions)) = self.packet_store.insert_parity_packet(parity_packet) 
                        {
                            // Decode
                            if let Ok(res) = block_decoder.decode() {
                                // filter decoded block by open positions and send them via socket_tx
                                res.into_iter()
                                    .enumerate()
                                    .filter(|(idx, _)| open_positions.contains(idx))
                                    .for_each(|(idx, packet)| {
                                        let sequence_number = base_sequence_number.wrapping_add(idx as SeqNInnerType);
                                        println!("Decoder decoded seq {sequence_number}");
                                        
                                        if let Some((deadline, payload)) = SourcePacket::strip_inner_header(packet) {
                                            self.timewheel.insert(SeqnOrPayload::Payload(payload), deadline - PRRT_DEADLINE_BUFFER.as_micros() as TimestampInnerType);
                                            self.decoder_to_receiver.push(sequence_number).unwrap_or_else(|e| {
                                                eprintln!(
                                                    "ERROR DECODER: decoder_to_receiver ring-buffer full, dropping sequence number {sequence_number} acknowledgement: {e}", 
                                                )
                                            }); 
                                        } else {
                                            eprintln!("ERROR DECODER: failed to produce payload from decoded packet, not enough bytes.");
                                        }
                                });
                            } else {
                                eprintln!("WARN: decoder failed");
                            }
                        };
                    },
                };
            }
            
            // We stop the thread if the sender dropped the channel. (propagate failure upwards)
            !self.decoder_from_receiver.is_abandoned()
        })

        
    }
}
