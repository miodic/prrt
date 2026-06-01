use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

use rtrb::{Consumer, Producer};
use prrt_core::{
    model::ChannelDelayModel,
    packet::DataPacket,
    receiver::{ReceivedPacket, ReceiverCore, ReceiverOutbox, ReceiverTracingRecorder},
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, cache::PacketBufferAllocator},
};

use crate::protocol_time::ClockState;

// -----------------------------------------------------------------------------
// Tracing
// -----------------------------------------------------------------------------

#[cfg(feature = "tracing")]
use prrt_core::receiver::ReceiverTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

#[cfg(feature = "tracing")]
pub struct LinuxReceiverTracer<'a> {
    pub outbox: &'a mut ReceiverTracingOutbox,
}

#[cfg(feature = "tracing")]
impl<'a> ReceiverTracingRecorder for LinuxReceiverTracer<'a> {
    fn record_source_received(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.source_received.push((now_nanos, seq));
    }
    fn record_parity_received(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8, index: u8) {
        self.outbox.parity_received.push((now_nanos, base_seq, k, index));
    }
    fn record_feedback_received(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.feedback_received.push((now_nanos, seq));
    }
    fn record_block_ack_received(&mut self, now_nanos: u64, seq: SequenceNumber, k: u8) {
        self.outbox.block_ack_received.push((now_nanos, seq, k));
    }
}

// -----------------------------------------------------------------------------
// Shared Context
// -----------------------------------------------------------------------------

pub struct SharedContext {
    pub core: ReceiverCore,
    pub outbox: ReceiverOutbox,
    pub receiver_to_decoder: Producer<DataPacket>,
    pub receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
    pub sender_delay_model: Arc<ChannelDelayModel>,
    pub sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    pub receiver_delivery_count: Arc<AtomicU64>,
    pub sender_e2e_plr: Arc<AtomicU32>,
    pub sender_channel_plr: Arc<AtomicU32>,
    pub undelivered_count: Arc<AtomicU64>,
    pub protocol_clock_sync_state: Arc<ClockState>,
    pub rx_allocator: PacketBufferAllocator,

    #[cfg(feature = "tracing")]
    pub receiver_to_tracer: TracingProducer<ReceiverTracingOutbox>,
}

impl SharedContext {
    pub fn process_network_packets(
        &mut self,
        received_packets: impl Iterator<Item = ReceivedPacket>,
        now_raw_nanos: u64,
        now_timestamp: Timestamp,
    ) {
        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxReceiverTracer { outbox: &mut self.receiver_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;

        let delivery_count = self.receiver_delivery_count.load(Ordering::Relaxed);
        let undelivered_count = self.undelivered_count.load(Ordering::Relaxed);

        self.core.process_network_packets(
            received_packets,
            now_raw_nanos,
            now_timestamp,
            delivery_count,
            undelivered_count,
            &self.sender_seqn_store,
            &self.sender_delay_model,
            &self.sender_e2e_plr,
            &self.sender_channel_plr,
            &mut self.outbox,
            tracer,
        );
    }

    pub fn process_decoder_messages(&mut self) {
        let decoder_iter = core::iter::from_fn(|| self.receiver_from_decoder.pop().ok());
        self.core.process_decoder_messages(decoder_iter, &mut self.outbox);
    }

    pub fn dispatch_ipc(&mut self) {
        // Dispatch jobs to decoder
        for job in self.outbox.decoder_jobs.drain(..) {
            let _ = self.receiver_to_decoder.push(job);
        }

        // Apply Time Sync updates directly to shared state
        for sync in self.outbox.time_sync_updates.drain(..) {
            self.protocol_clock_sync_state.update(sync.clock_offset_micros, 0, sync.sync_time_micros);
        }

        #[cfg(feature = "tracing")]
        {
            self.receiver_to_tracer.flush_tick();
        }
    }

    pub fn is_abandoned(&self) -> bool {
        self.receiver_to_decoder.is_abandoned() || self.receiver_from_decoder.is_abandoned()
    }
}