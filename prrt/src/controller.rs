use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{
    constants::{PRRT_TICK_DURATION, TRACE_BUFFER_SIZE_POLLING, TRACE_BUFFER_SIZE_SOURCE_MESSAGES},
    encoder::block_encoder::{CodeBlock, CodeBlockEncoder, mds::CauchyMdsBlockEncoder},
    impl_tracer,
    model::ChannelDelayModel,
    packet::{application::ApplicationPacket, source::SourcePacket},
    sender::SourcePacketOrBlock,
    threading::spawn_thread_with_timer,
    types::{
        AtomicSequenceNumberStore, ProtocolTime, SequenceNumber, Timestamp,
        timestamp::TimestampInnerType,
    },
};

use crate::model::application_datarate::{ApplicationDatarateModel, SourceDataRateModel};
use rtrb::{Consumer, Producer};

impl_tracer!(ControllerTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    source_packet_received: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    controller_to_sender_sp_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    controller_to_sender_block_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
});

#[derive(Debug)]
pub enum ControllerMessage {
    Configuration((f64, Duration)),
    Buffer((Vec<u8>, Timestamp)),
}

#[derive(Clone)]
pub struct Schedule {
    pub k: u16,
    pub n: u16,
    pub np: Vec<u8>,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            k: 1,
            n: 1,
            np: vec![0],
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
    tracing: ControllerTracing,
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
                CodeBlockEncoder::Mds(CauchyMdsBlockEncoder::new()),
            ),
            schedule,
            sequence_number,
            sender_seqn_store,
            sender_delay_model,
            tracing: ControllerTracing::new("PRRT-controller"),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        while let Ok(message) = self.controller_from_app.pop() {
            match message {
                ControllerMessage::Configuration((plr, delay)) => {
                    self.target_delay = delay;
                    self.target_plr = plr;
                }
                ControllerMessage::Buffer((payload, app_send_time)) => {
                    self.tracing
                        .source_packet_received
                        .record((ProtocolTime::now_raw_nanos(), self.sequence_number));
                    // TODO: maintain active SeqN window, clean expired sender_seqn_store ranges.

                    // 1. construct both the relevant packet types.
                    // deadline must be relative to receiver time, meaning we need to add the offset to it.
                    let deadline = app_send_time
                        + (self.target_delay.as_micros() as TimestampInnerType)
                            .wrapping_add_signed(ProtocolTime::clock_offset());

                    let application_packet: Arc<ApplicationPacket> =
                        Arc::new(ApplicationPacket::new(payload, deadline));
                    let source_packet: SourcePacket =
                        SourcePacket::new(Arc::clone(&application_packet), self.sequence_number);

                    // 2. send the SourcePacket to the sender for immediate dispatch.

                    self.controller_to_sender
                        .push(SourcePacketOrBlock::Sourcepacket(source_packet))
                        .unwrap_or_else(|_e| {
                            self.tracing
                                .controller_to_sender_sp_drops
                                .record((ProtocolTime::now_raw_nanos(), self.sequence_number));
                        });
                    self.sequence_number = self.sequence_number.wrapping_add(1);

                    // 3. manage the current block
                    if self.schedule.k > 0 && self.schedule.n > self.schedule.k {
                        // non-trivial code
                        let ready = self.block.push(application_packet); // TODO: this should accept &[u8] slice.
                        if ready {
                            // Send our current block off to the coder
                            // 1. create new block so we can swap.
                            let mut new_block = CodeBlock::new(
                                self.schedule.k as usize,
                                self.schedule.np.clone(),
                                (self.sender_delay_model.rtt().as_micros() as f64 * 2.) as u64, // TODO: make the 1.2 factor smaller and add variance of the RTT to the channel model
                                self.sequence_number,
                                CodeBlockEncoder::Mds(CauchyMdsBlockEncoder::new()),
                            );
                            // 2. swap current and the new block. new_block becomes the ready one.
                            std::mem::swap(&mut self.block, &mut new_block);
                            let current_block = new_block;
                            let block_seqn = current_block.base_sequence_number;

                            // 3. send the block off to the sender for processing
                            self.controller_to_sender
                                .push(SourcePacketOrBlock::Block(current_block))
                                .unwrap_or_else(|_e| {
                                    self.tracing
                                        .controller_to_sender_block_drops
                                        .record((ProtocolTime::now_raw_nanos(), block_seqn));
                                });

                            // 4. Find the new optimal schedule TODO: this might be too slow.
                            self.schedule.optimize();
                        }
                    } else {
                        // Find the new optimal schedule TODO: this might be too slow.
                        self.schedule.optimize();
                    }
                }
            }
        }

        // If any of the channels is abandoned, terminate the socket.
        if self.controller_from_app.is_abandoned() || self.controller_to_sender.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<ControllerTracing> {
        spawn_thread_with_timer("PRRT-controller", PRRT_TICK_DURATION, move |timer| {
            // Main polling loop - controlled by Controller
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
