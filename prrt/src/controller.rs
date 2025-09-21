use std::{sync::Arc, thread::JoinHandle, time::Duration};

use crate::{
    constants::DECODER_POLLING_INTERVAL,
    encoder::block_code::{CodeBlock, mds::CauchyMdsBlockEncoder},
    model::ChannelDelayModel,
    packet::{ControllerMessage, source::SourcePacket},
    sender::SourcePacketOrBlock,
    threading::spawn_polling_thread,
    types::{AtomicSequenceNumberStore, SequenceNumber},
};

use crate::model::application_datarate::{ApplicationDatarateModel, SourceDataRateModel};
use rtrb::{Consumer, Producer};

#[derive(Clone)]
pub struct Schedule {
    pub k: u16,
    pub n: u16,
    pub np: Vec<u8>,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            k: 2,
            n: 6,
            np: vec![2, 2, 1, 1],
        }
    }
}

impl Schedule {
    fn optimize(&mut self) {
        *self = Schedule::default();
    }
}

pub struct Controller {
    controller_from_app: Consumer<ControllerMessage>,
    controller_to_sender: Producer<SourcePacketOrBlock>,
    target_plr: f64,
    target_delay: Duration,
    source_rate_model: ApplicationDatarateModel,
    block: CodeBlock,
    schedule: Schedule,
    sequence_number: SequenceNumber,
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    sender_delay_model: Arc<ChannelDelayModel>,
}

impl Controller {
    pub fn new(
        controller_from_app: Consumer<ControllerMessage>,
        controller_to_sender: Producer<SourcePacketOrBlock>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
        sender_delay_model: Arc<ChannelDelayModel>,
    ) -> Self {
        let schedule = Schedule::default();
        let sequence_number = SequenceNumber::default();
        Controller {
            target_plr: 0.01,
            target_delay: Duration::from_millis(500),
            source_rate_model: ApplicationDatarateModel::Bounded(SourceDataRateModel::new(
                Duration::from_millis(100),
            )),
            controller_from_app,
            controller_to_sender,
            block: CodeBlock::new(
                schedule.k as usize,
                schedule.np.clone(),
                0,
                sequence_number,
                crate::encoder::block_code::CodeBlockEncoder::Mds(CauchyMdsBlockEncoder::new()),
            ),
            schedule,
            sequence_number,
            sender_seqn_store,
            sender_delay_model,
        }
    }
}

impl Controller {
    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-controller", DECODER_POLLING_INTERVAL, move || {
            while let Ok(message) = self.controller_from_app.pop() {
                match message {
                    ControllerMessage::Configuration((plr, delay)) => {
                        self.target_delay = delay;
                        self.target_plr = plr;
                    }
                    ControllerMessage::Buffer((p, app_send_time)) => {
                        // TODO: this is not optimized, too much stuff is cloned (copied_inner_bytes, schedule).
                        // TODO: maintain active SeqN window, clean expired sender_seqn_store ranges.

                        // clones p -> OH+IH+p
                        let deadline = app_send_time + self.target_delay.as_micros() as u64;
                        let sp: SourcePacket =
                            SourcePacket::new(&p, self.sequence_number, deadline);
                        let copied_inner_bytes: Vec<u8> = sp.internal_bytes().to_vec(); // TODO: remove this.

                        // clone sp
                        self.sequence_number = self.sequence_number.wrapping_add(1);
                        self.controller_to_sender.push(SourcePacketOrBlock::Sourcepacket(sp)).unwrap_or_else(|e| {
                            eprintln!(
                                "ERROR CONTROLLER: controller_to_sender ring-buffer full, dropping packet: {e}"
                            )
                        });

                        // consumes sp

                        if self.schedule.k > 0 && self.schedule.n > self.schedule.k {
                            // non-trivial code
                            let ready = self.block.push(copied_inner_bytes); // TODO: this should accept &[u8] slice.
                            if ready {
                                // Send our current block off to the coder
                                let mut new_block = CodeBlock::new(
                                    self.schedule.k as usize,
                                    self.schedule.np.clone(),
                                    (self.sender_delay_model.rtt().as_micros() as f64 * 2.) as u64, // TODO: make the 1.2 factor smaller and add vairance of the RTT to the channel model
                                    self.sequence_number,
                                    crate::encoder::block_code::CodeBlockEncoder::Mds(
                                        CauchyMdsBlockEncoder::new(),
                                    ),
                                );
                                std::mem::swap(&mut self.block, &mut new_block);
                                self.controller_to_sender
                                        .push(SourcePacketOrBlock::Block(new_block)).unwrap_or_else(|e| {
                                            eprintln!(
                                                "ERROR SCHEDULER: controller_to_encoder ring-buffer full, dropping block: {e}"
                                            )
                                        });
                                // Find the new optimal schedule
                                self.schedule.optimize();
                            }
                        } else {
                            // Find the new optimal schedule
                            self.schedule.optimize();
                        }
                    }
                }
            }

            !self.controller_to_sender.is_abandoned()
        })
    }
}
