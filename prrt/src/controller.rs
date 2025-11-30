pub(crate) mod incremental_search;
pub(crate) mod pi_control;
pub(crate) mod util;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{
    constants::{
        NC_LIMIT, PACKET_LOSS_DETECTION_RTT_FACTOR, PRRT_TICK_DURATION, RECEIVE_DELAY,
        RESPONSE_DELAY, TRACE_BUFFER_SIZE_POLLING, TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    },
    controller::{
        incremental_search::{TimeStats, incremental_search},
        pi_control::PIControl,
    },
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

use rtrb::{Consumer, Producer};

impl_tracer!(ControllerTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    source_packet_received: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    controller_to_sender_sp_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    controller_to_sender_block_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    controller_schedule_update_k: (u64, u16) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_p: (u64, u16) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_np: (u64, [u16; NC_LIMIT + 1]) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_ri: (u64, f64) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_expected_erasure_rate: (u64, f64) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_channel_model_error: (u64, f64) = TRACE_BUFFER_SIZE_POLLING,
    controller_schedule_update_packet_debt: (u64, f64) = TRACE_BUFFER_SIZE_POLLING,
});

#[derive(Debug)]
pub enum ControllerMessage {
    Configuration((f64, Duration)),
    Buffer((Vec<u8>, Timestamp)),
}

#[derive(Clone, Debug)]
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

pub struct Controller {
    controller_from_app: Consumer<ControllerMessage>,
    controller_to_sender: Producer<SourcePacketOrBlock>,
    target_plr: f64,
    target_delay: Duration,
    avg_source_interval: Duration,
    last_arrival: Option<Instant>,
    block: CodeBlock,
    schedule: Schedule,
    sequence_number: SequenceNumber,
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    sender_delay_model: Arc<ChannelDelayModel>,
    tracing: ControllerTracing,
    pi_control: PIControl,
    total_source_packets_sent: u64,
    expected_erasure_rate_mass: f64,
    current_schedule_expected_erasure_rate: f64,
    last_optimization_time: Instant,
    sender_source_packets_received: Arc<AtomicU64>,
    sender_delivery_count: Arc<AtomicU64>,
}

impl Controller {
    pub fn new(
        controller_from_app: Consumer<ControllerMessage>,
        controller_to_sender: Producer<SourcePacketOrBlock>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
        sender_delay_model: Arc<ChannelDelayModel>,
        sender_source_packets_received: Arc<AtomicU64>,
        sender_delivery_count: Arc<AtomicU64>,
    ) -> Self {
        let schedule = Schedule::default();
        let sequence_number = SequenceNumber::default();
        Controller {
            target_plr: 0.01,
            target_delay: Duration::from_millis(500),
            avg_source_interval: Duration::from_millis(10),
            last_arrival: None,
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
            pi_control: PIControl::new(),
            total_source_packets_sent: 0,
            expected_erasure_rate_mass: 0.,
            current_schedule_expected_erasure_rate: 0.,
            last_optimization_time: Instant::now(),
            sender_source_packets_received,
            sender_delivery_count,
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
                    let now = Instant::now();
                    if let Some(last) = self.last_arrival {
                        let delta = now.duration_since(last);
                        self.avg_source_interval =
                            self.avg_source_interval.mul_f64(0.9) + delta.mul_f64(0.1);
                    }
                    self.last_arrival = Some(now);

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
                    self.total_source_packets_sent += 1;
                    self.expected_erasure_rate_mass += self.current_schedule_expected_erasure_rate;

                    // 3. manage the current block
                    if self.schedule.k > 0 && self.schedule.n > self.schedule.k {
                        // non-trivial code
                        let ready = self.block.push(application_packet);
                        if ready {
                            // Send our current block off to the coder
                            // 1. create new block so we can swap.
                            let mut new_block = CodeBlock::new(
                                self.schedule.k as usize,
                                self.schedule.np.clone(),
                                (self.sender_delay_model.rtt().as_micros() as f64
                                    * PACKET_LOSS_DETECTION_RTT_FACTOR)
                                    as u64, // TODO: maybe add variance of the RTT to the channel model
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

                            self.optimize();
                        }
                    } else {
                        self.optimize();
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

    fn optimize(&mut self) {
        // Rate limit optimization, Effects should be able to manifest before applying another change.
        let rtt = self.sender_delay_model.rtt();
        let now = Instant::now();
        if now.duration_since(self.last_optimization_time) < rtt * NC_LIMIT as u32 {
            return;
        }
        self.last_optimization_time = now;

        let source_interval_secs = self.avg_source_interval.as_secs_f64().max(1e-9);

        // TODO: Maybe move the actual search into a separate thread? only worth if search takes longer than a protocol tick.
        // E2E erasure rate
        let e2e_delay_window = rtt.mul_f64(0.5) + self.target_delay;
        let e2e_packets_in_flight = e2e_delay_window.as_secs_f64() / source_interval_secs;

        let e2e_expected = (self.total_source_packets_sent as f64 - e2e_packets_in_flight).max(1.0);
        let e2e_delivered = self.sender_delivery_count.load(Ordering::Relaxed) as f64;

        let e2e_erasure_rate = (e2e_expected - e2e_delivered).max(0.0) / e2e_expected;

        // Channel erasure rate
        let channel_delay_window = rtt;
        let channel_packets_in_flight = channel_delay_window.as_secs_f64() / source_interval_secs;

        let channel_expected =
            (self.total_source_packets_sent as f64 - channel_packets_in_flight).max(1.0);
        let channel_received = self.sender_source_packets_received.load(Ordering::Relaxed) as f64;

        let channel_erasure_rate =
            (channel_expected - channel_received).max(0.0) / channel_expected;

        // Others
        let max_kp = 1024; // TODO: coding thread needs to control this, likely as an atomic variable.

        let timestats: TimeStats = TimeStats {
            source_interval: self.avg_source_interval,
            channel_interval: Duration::ZERO, //TODO: for now
            rtt,
            response_delay: RESPONSE_DELAY,
            receive_delay: RECEIVE_DELAY,
            packet_loss_detection_delay: rtt.mul_f64(PACKET_LOSS_DETECTION_RTT_FACTOR),
            target_delay: self.target_delay,
        };

        let (corrected_erasure_rate, channel_model_error, packet_debt) =
            match self.pi_control.get_corrected_erasure_rate(
                e2e_erasure_rate,
                self.target_plr,
                self.total_source_packets_sent,
                self.expected_erasure_rate_mass,
                channel_erasure_rate,
            ) {
                Ok(cer) => cer,
                Err(_) => {
                    println!("FATAL: Channel no longer controllable.");
                    return;
                }
            };

        if let Some((k, p, np, ri, expected_erasure_rate)) =
            incremental_search(corrected_erasure_rate, self.target_plr, &timestats, max_kp)
        {
            self.schedule.k = k;
            self.schedule.n = k + p;
            self.schedule.np = np.iter().map(|c| *c as u8).collect::<Vec<u8>>();
            self.current_schedule_expected_erasure_rate = expected_erasure_rate;
            self.tracing
                .controller_schedule_update_k
                .record((ProtocolTime::now_raw_nanos(), k));
            self.tracing
                .controller_schedule_update_p
                .record((ProtocolTime::now_raw_nanos(), p));
            self.tracing
                .controller_schedule_update_np
                .record((ProtocolTime::now_raw_nanos(), np));
            self.tracing
                .controller_schedule_update_ri
                .record((ProtocolTime::now_raw_nanos(), ri));
            self.tracing
                .controller_schedule_update_expected_erasure_rate
                .record((ProtocolTime::now_raw_nanos(), expected_erasure_rate));
            self.tracing
                .controller_schedule_update_channel_model_error
                .record((ProtocolTime::now_raw_nanos(), channel_model_error));
            self.tracing
                .controller_schedule_update_packet_debt
                .record((ProtocolTime::now_raw_nanos(), packet_debt));
            println!(
                "INFO: new schedule is k={k:3}, p={p:3}, np={np:?}, ri={ri:.5}, corr_er={corrected_erasure_rate:.5}, che={channel_model_error:.5}, debt={packet_debt}"
            )
        } else {
            println!("ERROR: NO VALID SCHEDULE FOUND!")
        }
    }
}
