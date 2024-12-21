use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, Sender},
    thread::{self, JoinHandle},
};

use gf_block_coder::decoder::BlockDecoder;

use crate::packet::{DataPacket, SourcePacket};

pub struct Decoder {
    decoder_rx: Receiver<DataPacket>,
    socket_tx: Sender<Vec<u8>>,
    block_store: HashMap<u32, Option<BlockDecoder>>,
    source_packet_sequence: HashMap<u32, SourcePacket>,
    source_packet_index_to_base_mapper: HashMap<u32, u32>,
}

impl Decoder {
    pub fn new(decoder_rx: Receiver<DataPacket>, socket_tx: Sender<Vec<u8>>) -> Self {
        Self {
            decoder_rx,
            socket_tx,
            block_store: HashMap::new(),
            source_packet_sequence: HashMap::new(),
            source_packet_index_to_base_mapper: HashMap::new(),
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("decoder"))
            .spawn(move || loop {
                match self.decoder_rx.recv() {
                    Ok(dp) => {
                        println!("decoder received new dp");
                        match dp {
                            // TODO: there are wrapping sequence number errors.
                            DataPacket::SourcePacket(source_packet) => {
                                let seq_n = source_packet.sequence_number();
                                if self.source_packet_index_to_base_mapper.contains_key(&seq_n) {
                                    // insert into block store
                                    let base_seq = *self.source_packet_index_to_base_mapper.get(&seq_n).unwrap();
                                    match self.block_store.get_mut(&base_seq) {
                                        Some(bs) => {
                                            if bs.insert((seq_n - base_seq) as usize, source_packet.clone().payload()) {
                                                // block is filled.
                                            }
                                        },
                                        None => todo!(),
                                    }
                                } else {
                                    // insert into source packet store
                                    self.source_packet_sequence.insert(seq_n, source_packet.clone());
                                }
                                self.socket_tx.send(source_packet.payload()).unwrap_or_else(|e| {
                                    eprintln!(
                                        "ERROR DECODER: failed to send source packet via socket_tx: {e}"
                                    )
                                });
                            }
                            DataPacket::ParityPacket(parity_packet) => {
                                println!("Decoder Receiving parity packet.");
                                let base_sequence_number = parity_packet.base_sequence_number();
                                let block_index = parity_packet.block_index();
                                let k = parity_packet.k();
                                match self.block_store.entry(base_sequence_number) {
                                    std::collections::hash_map::Entry::Occupied(mut decoder) => {
                                        decoder.get_mut().insert(block_index as usize, parity_packet.payload());
                                    },
                                    std::collections::hash_map::Entry::Vacant(vacant_entry) => {
                                        let mut block_decoder = BlockDecoder::new(k.into());
                                        // remove all existing source packets from the store.
                                        for i in 0..k as u32 {
                                            // move source packets to block store
                                            if self.source_packet_sequence.contains_key(&(base_sequence_number + i)) {
                                                let payload = self.source_packet_sequence.remove(&(base_sequence_number + i)).unwrap().payload();
                                                block_decoder.insert(i as usize, payload);
                                            }
                                            // update the mapper
                                            self.source_packet_index_to_base_mapper.insert(base_sequence_number + i, base_sequence_number);
                                        }
                                        // insert the received parity packet
                                        block_decoder.insert(block_index.into(), parity_packet.payload());
                                        vacant_entry.insert(block_decoder);
                                    },
                                }

                            }
                        }
                    }
                    Err(_) => {
                        break;
                    }
                }
            })
            .unwrap()
    }
}
