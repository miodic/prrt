

use std::{sync::{mpsc::{Receiver, Sender}, Arc, Mutex}, thread::{self, JoinHandle}};

use crate::{channel::ScheduledSender, constants::TS, packet::{source, timestamp::Timestamp, DataPacket, SourcePacket}, types::SequenceNumber};

use thread_priority::*;
use timerfd::{SetTimeFlags, TimerFd, TimerState};

mod packet_store;
use packet_store::PacketStore;



pub struct Decoder {
    decoder_rx: Receiver<DataPacket>,
    socket_tx: ScheduledSender<Vec<u8>>,
    store: Arc<Mutex<PacketStore>>,
}

impl Decoder {
    pub fn new(decoder_rx: Receiver<DataPacket>, socket_tx: ScheduledSender<Vec<u8>>) -> Self {
        Self {
            decoder_rx,
            socket_tx,
            store: Arc::new(Mutex::new(PacketStore::new())),
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("decoder"))
            .spawn(move || {

                // TODO: investigate ThreadPriority::Deadline for this.
                match set_current_thread_priority(ThreadPriority::Crossplatform(
                    ThreadPriorityValue::try_from(95u8).unwrap(),
                )) {
                    Ok(_) => (),
                    Err(e) => println!("WARN: Could not set thread priority of timer thread: {e}"),
                };










                

                loop {
                match self.decoder_rx.recv() {
                    Ok(dp) => {
                        match dp {
                            DataPacket::SourcePacket(source_packet) => {
                                let seq: SequenceNumber = source_packet.outer_packet_header.sequence_number.into();
                                let deadline: TS = source_packet.inner_packet_header.deadline;
                                let source_packet: Arc<SourcePacket> = Arc::new(source_packet);
                                // Prep
                                let store_clone: Arc<Mutex<PacketStore>> = Arc::clone(&self.store);
                                let source_packet_clone: Arc<SourcePacket> = Arc::clone(&source_packet);
                                // 1. check if packet is beyond deadline, if yes discard (deadline loss)
                                if Timestamp::now().gt(deadline) {
                                    continue;
                                }
                                // 2. check if sequence_number in sequence_number_store, if yes, discard (duplicate)
                                if self.store.lock().unwrap().contains(seq) {
                                    continue;
                                }
                                // 3. insert sequence_number into PacketStore
                                self.store.lock().unwrap().insert_source_packet(source_packet);   
                                
                                // 4. forward to application
                                println!("INFO: Decoder received seq {}", seq);
                                self.socket_tx.send_closure_with_delay(move || {
                                    // This guarantees the ARC to have rc=1.
                                    store_clone.lock().unwrap().prune(seq);
                                    let sp = match Arc::try_unwrap(source_packet_clone) {
                                        Ok(sp) => sp,
                                        Err(_) => panic!("FATAL: Delivery channel could not take ownership of SourcePacket."),
                                    };
                                    sp.payload().to_vec() // returns owned Vec.
                                }, Timestamp::now().duration_until_assume_future(deadline));
                                
                                                             
                            }
                            DataPacket::ParityPacket(parity_packet) => {
                                // 1. get base_sequence_number and k
                                let base_sequence_number = parity_packet.parity_packet_header.base_sequence_number;
                                let block_index = parity_packet.parity_packet_header.block_index;
                                let k = parity_packet.parity_packet_header.k;
                                println!("INFO: Decoder received par: base={base_sequence_number} k={k} pos={block_index}");
                                
                                match self.store.insert_parity_packet(parity_packet) {
                                    Some((block_decoder, open_positions)) => {
                                        // Decode
                                        if let Ok(res) = block_decoder.decode() {
                                            // filter decoded block by open positions and send them via socket_tx
                                            res.into_iter()
                                                .enumerate()
                                                .filter(|(idx, _)| open_positions.contains(idx))
                                                .for_each(|(idx, mut packet)| {
                                                    println!("Decoder decoded seq {}", base_sequence_number + idx as SequenceNumber);
                                                    
                                                    if let Ok(_deadline) = SourcePacket::strip_inner_header(&mut packet) {
                                                        if let Err(e) = self.socket_tx.send(packet) {
                                                            eprintln!("ERROR DECODER: failed to send source packet via socket_tx: {e}");
                                                        }
                                                    }
                                            });
                                        } else {
                                            eprintln!("ERR: decoder failed");
                                        }
                                    },
                                        None => continue,
                                    };
                                /*
                                // insert the parity packet into store, it returns the block decoder when decodable.
                                match self.store.insert_parity_packet(parity_packet) {
                                    Some((block_decoder, open_positions)) => {
                                        // Decode
                                        if let Ok(res) = block_decoder.decode() {
                                            // filter decoded block by open positions and send them via socket_tx
                                            res.into_iter()
                                                .enumerate()
                                                .filter(|(idx, _)| open_positions.contains(idx))
                                                .for_each(|(idx, mut packet)| {
                                                    println!("Decoder decoded seq {}", base_sequence_number + idx as SequenceNumber);
                                                    
                                                    if let Ok(_deadline) = SourcePacket::strip_inner_header(&mut packet) {
                                                        if let Err(e) = self.socket_tx.send(packet) {
                                                            eprintln!("ERROR DECODER: failed to send source packet via socket_tx: {e}");
                                                        }
                                                    }
                                            });
                                        } else {
                                            eprintln!("ERR: decoder failed");
                                        }
                                    },
                                        None => continue,
                                    };*/
                                
                                

                            
                            }
                        }
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
        })
            .unwrap()
    }
}



