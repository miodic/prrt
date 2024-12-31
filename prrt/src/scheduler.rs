use std::{
    collections::VecDeque,
    sync::{
        mpsc::{Receiver, Sender},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::{
    model::application_datarate::{self, SourceDataRateModel},
    packet::{DataPacket, Packet, SchedulerMessage, SourcePacket},
};

use application_datarate::ApplicationDatarateModel;
use gf_block_coder::encoder::BlockEncoder;

#[derive(Clone)]
pub struct Schedule {
    pub k: u16,
    pub n: u16,
    pub np: Vec<u8>,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            k: 4,
            n: 7,
            np: vec![3],
        }
    }
}

impl Schedule {
    fn optimize(&mut self) {
        *self = Schedule::default();
    }
}

pub struct Scheduler {
    target_plr: f64,
    target_delay: Duration,
    source_rate_model: ApplicationDatarateModel,
    encoder_tx: Sender<(BlockEncoder, Schedule)>,
    rx: Receiver<SchedulerMessage>,
    block: BlockEncoder,
    schedule: Schedule,
    sender_tx: Sender<DataPacket>,
    sequence_number: u32,
}

impl Scheduler {
    pub fn new(
        encoder_tx: Sender<(BlockEncoder, Schedule)>,
        rx: Receiver<SchedulerMessage>,
        sender_tx: Sender<DataPacket>,
    ) -> Self {
        Scheduler {
            target_plr: 0.01,
            target_delay: Duration::from_millis(100),
            source_rate_model: ApplicationDatarateModel::Bounded(SourceDataRateModel::new(
                Duration::from_millis(100),
            )),
            encoder_tx,
            rx,
            block: BlockEncoder::new(0),
            schedule: Schedule::default(),
            sender_tx,
            sequence_number: 0,
        }
    }
}

impl Scheduler {
    pub fn run(mut self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("scheduler"))
            .spawn(move || loop {
                match self.rx.recv() {
                    Ok(message) => match message {
                        SchedulerMessage::Configuration((plr, delay)) => {
                            self.target_delay = delay;
                            self.target_plr = plr;
                        },
                        SchedulerMessage::Buffer(p) => {
                        // This clones p and reserves header space.
                        let sp = SourcePacket::new(&p, self.sequence_number);
                        println!("seq1={}, seq2={}", sp.sequence_number(), self.sequence_number);

                        let source_packet = DataPacket::SourcePacket(SourcePacket::new(&p, self.sequence_number));
                        self.sequence_number = self.sequence_number.wrapping_add(1);
                        self.sender_tx.send(source_packet).unwrap_or_else(|e| {
                            eprintln!(
                                "ERROR SCHEDULER: failed to send source packet via sender_tx: {e}"
                            )
                        });
                        

                        self.block.push(p);
                        if self.block.len() == self.schedule.k as usize {
                            // Send our current block off to the coder
                            // TODO: Technically we only need to clone schedule.np?.
                            let mut new_block = BlockEncoder::new(self.sequence_number);
                            std::mem::swap(&mut self.block, &mut new_block);
                            self.encoder_tx
                                .send((new_block, self.schedule.clone())).unwrap_or_else(|e| {
                                    eprintln!(
                                        "ERROR SCHEDULER: failed to send source block via encoder_tx: {e}"
                                    )
                                });
                            // Find the new optimal schedule
                            self.schedule.optimize();
                        }
                        }
                    },
                    Err(_) => {
                        break;
                    }
                }
            })
            .unwrap()
    }
}
