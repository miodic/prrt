use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;

use rtrb::{Consumer, Producer};

use prrt_core::{
    packet::{DataPacket, SourcePacket},
    receive_store::{
        ReceiveStoreCore, ReceiveStoreOutbox, ReceiveStoreTracingRecorder, block_decoder::BlockDecoder,
    },
    types::{SequenceNumber, Timestamp, time_wheel::TimeWheelTracer},
};

use crate::{
    constants::PRRT_TICK_DURATION, protocol_time::ProtocolTime, threading::spawn_thread_with_timer
};

#[cfg(feature = "tracing")]
use prrt_core::receive_store::ReceiveStoreTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

pub struct LinuxReceiveStoreTracer<'a> {
    pub outbox: &'a mut ReceiveStoreTracingOutbox,
}

impl<'a> TimeWheelTracer for LinuxReceiveStoreTracer<'a> {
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

impl<'a> ReceiveStoreTracingRecorder for LinuxReceiveStoreTracer<'a> {
    fn record_source_packet_received(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.source_received.push((now_nanos, seq));
    }
    fn record_source_packet_delivered(&mut self, now_nanos: u64, seq: SequenceNumber) {
        self.outbox.source_delivered.push((now_nanos, seq));
    }
    fn record_parity_packet_received(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8) {
        self.outbox.parity_received.push((now_nanos, base_seq, k));
    }
}

pub struct ReceiveStoreRunner {
    core: ReceiveStoreCore,
    outbox: ReceiveStoreOutbox,
    #[cfg(feature = "tracing")]
    receive_store_to_tracer: TracingProducer<ReceiveStoreTracingOutbox>,

    receive_store_from_receiver: Consumer<DataPacket>,
    receive_store_to_receiver: Producer<(SequenceNumber, u8)>,
    receive_store_to_app: Producer<Arc<SourcePacket>>,
    receive_store_to_decoder: Producer<(BlockDecoder, SequenceNumber, u8)>,
    receive_store_from_decoder: Consumer<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
}

impl ReceiveStoreRunner {
    pub fn new(
        receive_store_from_receiver: Consumer<DataPacket>,
        receive_store_to_receiver: Producer<(SequenceNumber, u8)>,
        receive_store_to_app: Producer<Arc<SourcePacket>>,
        receive_store_to_decoder: Producer<(BlockDecoder, SequenceNumber, u8)>,
        receive_store_from_decoder: Consumer<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
        receive_store_to_tracer: TracingProducer<ReceiveStoreTracingOutbox>,
        undelivered_count: Arc<AtomicU64>,
    ) -> Self {
        let now = ProtocolTime::now();
        let core = ReceiveStoreCore::new(now, undelivered_count);

        Self {
            core,
            outbox: ReceiveStoreOutbox::new(),
            receive_store_to_tracer,
            receive_store_from_receiver,
            receive_store_to_receiver,
            receive_store_to_app,
            receive_store_to_decoder,
            receive_store_from_decoder,
        }
    }

    fn apply_side_effects(&mut self, now_raw_nanos: u64) {
        
        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxReceiveStoreTracer { outbox: &mut self.receive_store_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;
        // 1. Deliver Payload to Application
        for source_packet in self.outbox.app_deliveries.drain(..) {
            let seq = source_packet.seq().unwrap();
            if self.receive_store_to_app.push(source_packet).is_err() {
                //TODO: self.tracing.receive_store_to_app_drops.record((now_raw_nanos, seq));
            } else {
                tracer.record_source_packet_delivered(now_raw_nanos, seq);
            }
        }

        // 2. Dispatch Decoding Jobs
        for job in self.outbox.decoder_jobs.drain(..) {
            let _ = self.receive_store_to_decoder.push(job);
        }

        // 3. Dispatch Receiver Acks
        for (base_seq, k) in self.outbox.receiver_acks.drain(..) {
            if self.receive_store_to_receiver.push((base_seq, k)).is_err() {
                 // TODO: self.tracing.receive_store_to_receiver_drops.record((now_raw_nanos, base_seq));
            }
        }

        self.outbox.clear();
    

        #[cfg(feature = "tracing")]
        {
            self.receive_store_to_tracer.flush_tick();
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();
        let now_raw_micros = now_raw_nanos / 1_000;
        let now_timestamp = Timestamp::from_raw_micros(now_raw_micros);

        {
            #[cfg(feature = "tracing")]
            let mut linux_tracer = LinuxReceiveStoreTracer { outbox: &mut self.receive_store_to_tracer.current_tick };
            #[cfg(feature = "tracing")]
            let tracer = &mut linux_tracer;

            #[cfg(not(feature = "tracing"))]
            let mut empty_tracer = ();
            #[cfg(not(feature = "tracing"))]
            let tracer = &mut empty_tracer;

            // 1. Advance the Timewheel
            self.core.tick(now_timestamp, &mut self.outbox, tracer);

            // 2. Process Network Packets
            let dp_iter = core::iter::from_fn(|| self.receive_store_from_receiver.pop().ok());
            self.core.process_network_packets(
                dp_iter,
                now_raw_nanos,
                now_timestamp,
                &mut self.outbox,
                tracer,
            );

            // 3. Process Decoder Responses
            let dec_iter = core::iter::from_fn(|| self.receive_store_from_decoder.pop().ok());
            self.core.process_decoder_messages_with_outbox(dec_iter, &mut self.outbox);
        }
        // 4. Dispatch external IO channels
        self.apply_side_effects(now_raw_nanos);

        // 5. Check abandonment
        if self.receive_store_from_receiver.is_abandoned()
            || self.receive_store_to_app.is_abandoned()
            || self.receive_store_to_receiver.is_abandoned()
        {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-receive_store", PRRT_TICK_DURATION, move |timer| {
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