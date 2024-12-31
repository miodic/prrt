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
}

impl Decoder {
    pub fn new(decoder_rx: Receiver<DataPacket>, socket_tx: Sender<Vec<u8>>) -> Self {
        Self {
            decoder_rx,
            socket_tx,
        }
    }

    pub fn run(self) -> JoinHandle<()> {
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
                                println!("Decoder received seq {seq_n}");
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
                                println!("Decoder received par {base_sequence_number} {block_index} {k}");
                                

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
