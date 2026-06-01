use std::sync::Arc;
use rtrb::{Consumer, Producer};
use prrt_core::{
    encoder::block_encoder::CodeBlock,
    packet::parity::ParityPacket,
    sender::{SenderCore, SenderOutbox, SourcePacketOrBlock, SenderTracingRecorder},
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, time_wheel::TimeWheelTracer},
};
use crate::protocol_time::ProtocolTime;

// -----------------------------------------------------------------------------
// Tracing
// -----------------------------------------------------------------------------

#[cfg(feature = "tracing")]
use prrt_core::sender::SenderTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

#[cfg(feature = "tracing")]
pub struct LinuxSenderTracer<'a> {
    pub outbox: &'a mut SenderTracingOutbox,
}

#[cfg(feature = "tracing")]
impl<'a> SenderTracingRecorder for LinuxSenderTracer<'a> {
    fn record_source_scheduled(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.source_scheduled.push((now_nanos, seq));
    }

    fn record_parity_scheduled(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8, index: u8) {
        self.outbox.parity_scheduled.push((now_nanos, base_seq, k, index));
    }

    fn record_encoding_job_scheduled(&mut self, now_nanos: u64, cycle: u8, base_seq: SequenceNumber) {
        self.outbox.encoding_scheduled.push((now_nanos, cycle, base_seq));
    }
}

#[cfg(feature = "tracing")]
impl<'a> TimeWheelTracer for LinuxSenderTracer<'a> {
    fn record_advance_start(&mut self, target: Timestamp) {
        let start_time = ProtocolTime::now_raw_nanos();
        self.outbox.time_wheel.advance_start.push((start_time, target));
    }

    fn record_advance_end(&mut self, elements_expired: usize) {
        let end_time = ProtocolTime::now_raw_nanos();
        self.outbox.time_wheel.advance_end.push((end_time, elements_expired));
    }

    fn record_cascade(&mut self, wheel_level: usize, elements_moved: usize) {
        self.outbox.time_wheel.cascade.push((wheel_level, elements_moved));
    }
}

// -----------------------------------------------------------------------------
// Shared Context
// -----------------------------------------------------------------------------

pub struct SharedContext {
    pub core: SenderCore,
    pub outbox: SenderOutbox,
    pub sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    pub sender_from_controller: Consumer<SourcePacketOrBlock>,
    pub sender_to_encoder: Producer<(u8, Arc<CodeBlock>)>,
    pub sender_from_encoder: Consumer<(ParityPacket, Option<Timestamp>)>,

    #[cfg(feature = "tracing")]
    pub sender_to_tracer: TracingProducer<SenderTracingOutbox>,
}

impl SharedContext {
    pub fn process_inputs_and_tick(&mut self, now_raw_nanos: u64, now: Timestamp) {
        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxSenderTracer { outbox: &mut self.sender_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;

        // 1. Drain Controller using batching
        let controller_slots = self.sender_from_controller.slots();
        if controller_slots > 0 {
            if let Ok(chunk) = self.sender_from_controller.read_chunk(controller_slots) {
                self.core.process_controller_messages(chunk.into_iter(), now_raw_nanos, &mut self.outbox, tracer);
            }
        }

        // 2. Drain Encoder using batching
        let encoder_slots = self.sender_from_encoder.slots();
        if encoder_slots > 0 {
            if let Ok(chunk) = self.sender_from_encoder.read_chunk(encoder_slots) {
                self.core.process_encoder_messages(chunk.into_iter(), now_raw_nanos, &mut self.outbox, tracer);
            }
        }

        // 3. Core Protocol Tick 
        self.core.tick(now, now_raw_nanos, &self.sender_seqn_store, &mut self.outbox, tracer);
    }

    pub fn dispatch_ipc(&mut self) {
        // Dispatch chunked IPC actions (Encoding jobs)
        let write_count = self.outbox.encoding_jobs.len().min(self.sender_to_encoder.slots());
        if write_count > 0 {
            if let Ok(mut chunk) = self.sender_to_encoder.write_chunk_uninit(write_count) {
                chunk.fill_from_iter(self.outbox.encoding_jobs.drain(..write_count));
            }
        }

        #[cfg(feature = "tracing")]
        {
            self.sender_to_tracer.flush_tick();
        }
    }

    pub fn is_abandoned(&self) -> bool {
        self.sender_from_controller.is_abandoned()
            || self.sender_from_encoder.is_abandoned()
            || self.sender_to_encoder.is_abandoned()
    }
}