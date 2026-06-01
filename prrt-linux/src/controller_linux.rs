use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::thread::JoinHandle;

use rtrb::{Consumer, Producer};

use prrt_core::{
    constants::NC_LIMIT,
    controller::{
        ControllerCore, ControllerMessage, ControllerOutbox, ControllerTracingRecorder,
    },
    model::ChannelDelayModel,
    packet::Probability32,
    sender::SourcePacketOrBlock,
    types::{SequenceNumber, AtomicSequenceNumberStore},
};

use crate::{
    constants::PRRT_TICK_DURATION,
    protocol_time::{ClockState, ProtocolTime},
    threading::spawn_thread_with_timer,
};


#[cfg(feature = "tracing")]
use prrt_core::controller::ControllerTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

pub struct LinuxControllerTracer<'a> {
    pub outbox: &'a mut ControllerTracingOutbox,
}

impl<'a> ControllerTracingRecorder for LinuxControllerTracer<'a> {
    fn record_source_packet_received(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.source_packet_received.push((now_nanos, seq));
    }
    fn record_schedule_update_k(&mut self, now_nanos: u64, k: u16) {
        self.outbox.schedule_update_k.push((now_nanos, k));
    }
    fn record_schedule_update_p(&mut self, now_nanos: u64, p: u16) {
        self.outbox.schedule_update_p.push((now_nanos, p));
    }
    fn record_schedule_update_np(&mut self, now_nanos: u64, np: &[u16; NC_LIMIT + 1]) {
        self.outbox.schedule_update_np.push((now_nanos, *np));
    }
    fn record_schedule_update_ri(&mut self, now_nanos: u64, ri: f64) {
        self.outbox.schedule_update_ri.push((now_nanos, ri));
    }
    fn record_e2e_erasure_rate(&mut self, now_nanos: u64, rate: f64) {
        self.outbox.e2e_erasure_rate.push((now_nanos, rate));
    }
    fn record_local_erasure_rate(&mut self, now_nanos: u64, rate: f64) {
        self.outbox.local_erasure_rate.push((now_nanos, rate));
    }
    fn record_schedule_expected_erasure_rate(&mut self, now_nanos: u64, rate: f64) {
        self.outbox.schedule_expected_erasure_rate.push((now_nanos, rate));
    }
    fn record_schedule_packet_debt(&mut self, now_nanos: u64, debt: f64) {
        self.outbox.schedule_packet_debt.push((now_nanos, debt));
    }
    fn record_corrected_erasure_rate(&mut self, now_nanos: u64, rate: f64) {
        self.outbox.corrected_erasure_rate.push((now_nanos, rate));
    }
    fn record_integral_error(&mut self, now_nanos: u64, error: f64) {
        self.outbox.integral_error.push((now_nanos, error));
    }
    fn record_basis_rate(&mut self, now_nanos: u64, rate: f64) {
        self.outbox.basis_rate.push((now_nanos, rate));
    }
}

pub struct ControllerRunner {
    core: ControllerCore,
    outbox: ControllerOutbox,
    #[cfg(feature = "tracing")]
    controller_to_tracer: TracingProducer<ControllerTracingOutbox>,

    controller_from_app: Consumer<ControllerMessage>,
    controller_to_sender: Producer<SourcePacketOrBlock>,
    
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    sender_delay_model: Arc<ChannelDelayModel>,
    sender_e2e_plr: Arc<AtomicU32>,
    sender_channel_plr: Arc<AtomicU32>,
    clock_state: Arc<ClockState>,
}

impl ControllerRunner {
    pub fn new(
        controller_from_app: Consumer<ControllerMessage>,
        controller_to_sender: Producer<SourcePacketOrBlock>,
        controller_to_tracer: TracingProducer<ControllerTracingOutbox>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
        sender_delay_model: Arc<ChannelDelayModel>,
        sender_e2e_plr: Arc<AtomicU32>,
        sender_channel_plr: Arc<AtomicU32>,
        clock_state: Arc<ClockState>,
    ) -> Self {
        let now_raw_micros = ProtocolTime::now_raw_micros();
        Self {
            core: ControllerCore::new(now_raw_micros),
            outbox: ControllerOutbox::new(),
            controller_to_tracer,
            controller_from_app,
            controller_to_sender,
            sender_seqn_store,
            sender_delay_model,
            sender_e2e_plr,
            sender_channel_plr,
            clock_state,
        }
    }

    fn apply_side_effects(&mut self, now_raw_nanos: u64) {
        // 1. Dispatch IPC Actions to Sender
        for msg in self.outbox.sender_messages.drain(..) {
            if self.controller_to_sender.push(msg).is_err() {
                // TODO: self.tracing.controller_to_sender_sp_drops.record(...)
            }
        }

        // 2. Update Shared Configuration State
        if let Some(guess) = self.outbox.channel_plr_guess_update.take() {
            let _ = self.sender_channel_plr.compare_exchange(
                0,
                Probability32::from(guess).value,
                Ordering::SeqCst,
                Ordering::Relaxed,
            );
        }

        self.outbox.clear();

        #[cfg(feature = "tracing")]
        {
            self.controller_to_tracer.flush_tick();
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();
        let now_raw_micros = now_raw_nanos / 1_000;
        
        let current_rtt = self.sender_delay_model.rtt();
        let clock_offset = self.clock_state.offset.load(Ordering::Relaxed);
        
        // 1. Query the shared state for sync status
        let is_sync = self.clock_state.is_sync(); 
        
        let e2e_erasure_rate: f64 = Probability32 {
            value: self.sender_e2e_plr.load(Ordering::Relaxed),
        }.into();
        
        let channel_erasure_rate: f64 = Probability32 {
            value: self.sender_channel_plr.load(Ordering::Relaxed),
        }.into();

        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxControllerTracer { outbox: &mut self.controller_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;

        // 2. Process Messages from the App
        let app_iter = core::iter::from_fn(|| self.controller_from_app.pop().ok());
        self.core.process_messages(
            app_iter,
            now_raw_nanos,
            clock_offset,
            is_sync,
            current_rtt,
            e2e_erasure_rate,
            &mut self.outbox,
            tracer,
        );

        // 3. Periodic State Maintenance
        self.core.tick(
            now_raw_nanos, 
            now_raw_micros, 
            channel_erasure_rate, 
            tracer
        );

        // 4. Dispatch
        self.apply_side_effects(now_raw_nanos);

        // 5. Abandonment Checks
        if self.controller_from_app.is_abandoned() || self.controller_to_sender.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-controller", PRRT_TICK_DURATION, move |timer| {
            loop {
                let _count = timer.read();
                
                self.task(&terminate);
                
                if terminate.load(Ordering::Relaxed) {
                    break;
                }
            }
        })
    }
}