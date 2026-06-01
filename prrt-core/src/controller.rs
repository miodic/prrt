extern crate alloc;
use alloc::{sync::Arc, vec, vec::Vec};
use core::time::Duration;

mod pi_control;
mod incremental_search;
mod util;

use crate::{
    constants::{EXPECTED_PACKETS_PER_TICK, NC_LIMIT, PACKET_LOSS_DETECTION_RTT_FACTOR, RECEIVE_DELAY, RESPONSE_DELAY},
    controller::{
        incremental_search::{TimeStats, incremental_search},
        pi_control::PIControl,
    },
    encoder::block_encoder::{CodeBlock, CodeBlockEncoder, mds::CauchyMdsBlockEncoder},
    packet::source::SourcePacket,
    sender::SourcePacketOrBlock,
    types::{SequenceNumber, Timestamp, cache::TxDatagram, timestamp::TimestampInnerType},
};

#[derive(Debug)]
pub enum ControllerMessage {
    Configuration((f64, Duration)),
    Buffer((TxDatagram, Timestamp)),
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

pub struct ControllerOutbox {
    pub sender_messages: Vec<SourcePacketOrBlock>,
    pub channel_plr_guess_update: Option<f64>,
}

impl ControllerOutbox {
    pub fn new() -> Self {
        Self {
            sender_messages: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            channel_plr_guess_update: None,
        }
    }

    pub fn clear(&mut self) {
        self.sender_messages.clear();
        self.channel_plr_guess_update = None;
    }
}

pub struct ControllerTracingOutbox {
    pub source_packet_received: Vec<(u64, SequenceNumber)>,
    pub schedule_update_k: Vec<(u64, u16)>,
    pub schedule_update_p: Vec<(u64, u16)>,
    pub schedule_update_np: Vec<(u64, [u16; NC_LIMIT + 1])>,
    pub schedule_update_ri: Vec<(u64, f64)>,
    pub e2e_erasure_rate: Vec<(u64, f64)>,
    pub local_erasure_rate: Vec<(u64, f64)>,
    pub schedule_expected_erasure_rate: Vec<(u64, f64)>,
    pub schedule_packet_debt: Vec<(u64, f64)>,
    pub corrected_erasure_rate: Vec<(u64, f64)>,
    pub integral_error: Vec<(u64, f64)>,
    pub basis_rate: Vec<(u64, f64)>,
}

impl ControllerTracingOutbox {
    pub fn new() -> Self {
        Self {
            source_packet_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_update_k: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_update_p: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_update_np: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_update_ri: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            e2e_erasure_rate: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            local_erasure_rate: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_expected_erasure_rate: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            schedule_packet_debt: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            corrected_erasure_rate: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            integral_error: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            basis_rate: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.source_packet_received.clear();
        self.schedule_update_k.clear();
        self.schedule_update_p.clear();
        self.schedule_update_np.clear();
        self.schedule_update_ri.clear();
        self.e2e_erasure_rate.clear();
        self.local_erasure_rate.clear();
        self.schedule_expected_erasure_rate.clear();
        self.schedule_packet_debt.clear();
        self.corrected_erasure_rate.clear();
        self.integral_error.clear();
        self.basis_rate.clear();
    }
}

pub trait ControllerTracingRecorder {
    fn record_source_packet_received(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_schedule_update_k(&mut self, now_nanos: u64, k: u16) {}
    fn record_schedule_update_p(&mut self, now_nanos: u64, p: u16) {}
    fn record_schedule_update_np(&mut self, now_nanos: u64, np: &[u16; NC_LIMIT + 1]) {}
    fn record_schedule_update_ri(&mut self, now_nanos: u64, ri: f64) {}
    fn record_e2e_erasure_rate(&mut self, now_nanos: u64, rate: f64) {}
    fn record_local_erasure_rate(&mut self, now_nanos: u64, rate: f64) {}
    fn record_schedule_expected_erasure_rate(&mut self, now_nanos: u64, rate: f64) {}
    fn record_schedule_packet_debt(&mut self, now_nanos: u64, debt: f64) {}
    fn record_corrected_erasure_rate(&mut self, now_nanos: u64, rate: f64) {}
    fn record_integral_error(&mut self, now_nanos: u64, error: f64) {}
    fn record_basis_rate(&mut self, now_nanos: u64, rate: f64) {}
}

impl ControllerTracingRecorder for () {}

pub struct ControllerCore {
    target_plr: f64,
    target_delay: Duration,
    avg_source_interval: Duration,
    last_arrival_micros: Option<u64>,
    block: CodeBlock,
    pub schedule: Schedule,
    sequence_number: SequenceNumber,
    pi_control: PIControl,
    total_source_packets_sent: u64,
    current_schedule_expected_erasure_rate: f64,
    last_optimization_time_micros: Option<u64>,
    last_observation_time_micros: u64,
}

impl ControllerCore {
    pub fn new(now_raw_micros: u64) -> Self {
        let schedule = Schedule::default();
        let sequence_number = SequenceNumber::default();
        Self {
            target_plr: 0.01,
            target_delay: Duration::from_millis(500),
            avg_source_interval: Duration::from_millis(1),
            last_arrival_micros: None,
            block: CodeBlock::new(
                schedule.k as usize,
                schedule.np.clone(),
                0,
                sequence_number,
                CodeBlockEncoder::Mds(CauchyMdsBlockEncoder::new()),
                Timestamp::from_raw_micros(now_raw_micros)
                
            ),
            schedule,
            sequence_number,
            pi_control: PIControl::new(0.01),
            total_source_packets_sent: 0,
            current_schedule_expected_erasure_rate: 0.,
            last_optimization_time_micros: None,
            last_observation_time_micros: now_raw_micros,
        }
    }

    pub fn process_messages(
        &mut self,
        messages: impl Iterator<Item = ControllerMessage>,
        now_raw_nanos: u64,
        clock_offset: i64,
        is_sync: bool,
        current_rtt: Duration,
        e2e_erasure_rate: f64,
        outbox: &mut ControllerOutbox,
        tracing: &mut impl ControllerTracingRecorder,
    ) {
        let now_raw_micros: u64 = now_raw_nanos / 1_000;
        let now_timestamp: Timestamp = Timestamp::from_raw_micros(now_raw_micros);

        for message in messages {
            match message {
                ControllerMessage::Configuration((plr, delay)) => {
                    self.target_delay = delay;
                    self.target_plr = plr;
                    
                    let channel_plr_guess =
                        1.0 / (1.0 + (-((plr / (1.0 - plr)).ln() + 10.0_f64.ln())).exp());
                    
                    outbox.channel_plr_guess_update = Some(channel_plr_guess);
                    self.pi_control = PIControl::new(plr);

                    let timestats = TimeStats {
                        source_interval: self.avg_source_interval,
                        channel_interval: Duration::ZERO,
                        rtt: delay * 2,
                        response_delay: RESPONSE_DELAY,
                        receive_delay: RECEIVE_DELAY,
                        packet_loss_detection_delay: Duration::from_millis(1),
                        target_delay: self.target_delay,
                    };
                    self.search(channel_plr_guess, &timestats, 1024, now_raw_nanos, tracing);
                }
                ControllerMessage::Buffer((datagram, app_send_time)) => {
                    if let Some(last) = self.last_arrival_micros {
                        let delta = Duration::from_micros(now_raw_micros.saturating_sub(last));
                        self.avg_source_interval = self.avg_source_interval.mul_f64(0.9) + delta.mul_f64(0.1);
                    }
                    self.last_arrival_micros = Some(now_raw_micros);

                    tracing.record_source_packet_received(now_raw_nanos, self.sequence_number);

                    let deadline = app_send_time + (self.target_delay.as_micros() as TimestampInnerType).wrapping_add_signed(clock_offset);

                    let source_packet = Arc::new(SourcePacket::new(datagram, self.sequence_number, deadline, is_sync));

                    outbox.sender_messages.push(SourcePacketOrBlock::Sourcepacket(Arc::clone(&source_packet)));
                    
                    self.sequence_number = self.sequence_number.wrapping_add(1);
                    self.total_source_packets_sent += 1;

                    if self.schedule.k > 0 && self.schedule.n > self.schedule.k {
                        let ready = self.block.push(source_packet, now_timestamp);
                        if ready {
                            let mut new_block = CodeBlock::new(
                                self.schedule.k as usize,
                                self.schedule.np.clone(),
                                (current_rtt.as_micros() as f64 * PACKET_LOSS_DETECTION_RTT_FACTOR) as u64,
                                self.sequence_number,
                                CodeBlockEncoder::Mds(CauchyMdsBlockEncoder::new()),
                                now_timestamp
                            );
                            
                            core::mem::swap(&mut self.block, &mut new_block);
                            let current_block = new_block;

                            outbox.sender_messages.push(SourcePacketOrBlock::Block(current_block));

                            self.optimize(now_raw_nanos, now_raw_micros, current_rtt, e2e_erasure_rate, tracing);
                        }
                    } else {
                        self.optimize(now_raw_nanos, now_raw_micros, current_rtt, e2e_erasure_rate, tracing);
                    }
                }
            }
        }
    }

    pub fn tick(
        &mut self,
        now_raw_nanos: u64,
        now_raw_micros: u64,
        channel_erasure_rate: f64,
        tracing: &mut impl ControllerTracingRecorder,
    ) {
        let dt_micros = now_raw_micros.saturating_sub(self.last_observation_time_micros);
        let dt = Duration::from_micros(dt_micros);
        
        if dt >= Duration::from_millis(10) {
            self.last_observation_time_micros = now_raw_micros;
            
            let pps_estimate = if self.avg_source_interval.as_micros() > 0 {
                1.0 / self.avg_source_interval.as_secs_f64()
            } else {
                30.0
            };

            let local_erasure_rate =
                self.pi_control.update_observer(channel_erasure_rate, pps_estimate, dt);
                
            tracing.record_local_erasure_rate(now_raw_nanos, local_erasure_rate);
        }
    }

    fn optimize(
        &mut self,
        now_raw_nanos: u64,
        now_raw_micros: u64,
        rtt: Duration,
        e2e_erasure_rate: f64,
        tracing: &mut impl ControllerTracingRecorder,
    ) {
        match self.last_optimization_time_micros {
            Some(previous_optimization) => {
                let diff = Duration::from_micros(now_raw_micros.saturating_sub(previous_optimization));
                if diff < rtt * 2_u32 {
                    return;
                } else {
                    self.last_optimization_time_micros = Some(now_raw_micros);
                }
            }
            None => {
                self.last_optimization_time_micros = Some(now_raw_micros);
                return;
            }
        }

        let max_kp = 1024;
        let timestats = TimeStats {
            source_interval: self.avg_source_interval,
            channel_interval: Duration::ZERO,
            rtt,
            response_delay: RESPONSE_DELAY,
            receive_delay: RECEIVE_DELAY,
            packet_loss_detection_delay: rtt.mul_f64(PACKET_LOSS_DETECTION_RTT_FACTOR) - rtt,
            target_delay: self.target_delay,
        };

        if let Ok((corrected_erasure_rate, packet_debt, integral_error, basis_rate)) = 
            self.pi_control.compute_control_action(e2e_erasure_rate, self.target_plr, self.total_source_packets_sent) 
        {
            self.search(corrected_erasure_rate, &timestats, max_kp, now_raw_nanos, tracing);

            tracing.record_schedule_packet_debt(now_raw_nanos, packet_debt);
            tracing.record_e2e_erasure_rate(now_raw_nanos, e2e_erasure_rate);
            tracing.record_corrected_erasure_rate(now_raw_nanos, corrected_erasure_rate);
            tracing.record_integral_error(now_raw_nanos, integral_error);
            tracing.record_basis_rate(now_raw_nanos, basis_rate);
        }
    }

    fn search(
        &mut self, 
        corrected_erasure_rate: f64, 
        timestats: &TimeStats, 
        max_kp: u16,
        now_raw_nanos: u64,
        tracing: &mut impl ControllerTracingRecorder,
    ) {
        if let Some((k, p, np, ri, expected_erasure_rate)) =
            incremental_search(corrected_erasure_rate, self.target_plr, timestats, max_kp)
        {
            self.schedule.k = k;
            self.schedule.n = k + p;
            self.schedule.np = np.iter().map(|c| *c as u8).collect::<Vec<u8>>();
            self.current_schedule_expected_erasure_rate = expected_erasure_rate;
            
            tracing.record_schedule_update_k(now_raw_nanos, k);
            tracing.record_schedule_update_p(now_raw_nanos, p);
            tracing.record_schedule_update_np(now_raw_nanos, &np);
            tracing.record_schedule_update_ri(now_raw_nanos, ri);
            tracing.record_schedule_expected_erasure_rate(now_raw_nanos, expected_erasure_rate);
        }
    }
}