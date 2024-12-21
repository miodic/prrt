use std::{
    collections::VecDeque,
    sync::{
        mpsc::{Receiver, Sender},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
};

use gf_block_coder::{self, encoder::BlockEncoder};

use crate::{
    packet::{DataPacket, ParityPacket},
    scheduler::Schedule,
};

pub struct Encoder {
    rx: Receiver<(BlockEncoder, Schedule)>,
    sender_tx: Sender<DataPacket>,
}

impl Encoder {
    pub fn new(rx: Receiver<(BlockEncoder, Schedule)>, sender_tx: Sender<DataPacket>) -> Self {
        Self { rx, sender_tx }
    }

    pub fn run(self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("encoder"))
            .spawn(move || loop {
                match self.rx.recv() {
                    Ok((mut enc, sched)) => {
                        // TODO: parallelization
                        // TODO: encode should work on the packet vector directly to avoid a clone.
                        let shards: Vec<Vec<u8>> = enc.encode((sched.n - sched.k).into());

                        for (i, shard) in shards.iter().enumerate() {
                            // TODO: use NP here?
                            let _ =
                                self.sender_tx
                                    .send(DataPacket::ParityPacket(ParityPacket::new(
                                        shard,
                                        i as u8,
                                        enc.base_seq(),
                                        sched.k as u8,
                                    )));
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
