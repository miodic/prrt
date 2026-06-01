use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

use prrt_core::{
    encoder::{EncoderCore, EncoderOutbox, block_encoder::CodeBlock}, 
    packet::parity::ParityPacket, 
    types::{Timestamp, cache::PacketBufferAllocator}
};
use crate::{
    constants::PRRT_TICK_DURATION, protocol_time::ProtocolTime, threading::spawn_thread_with_timer
};

#[cfg(feature = "tracing")]
use prrt_core::encoder::{EncoderTracingOutbox, EncoderTracingRecorder};
#[cfg(feature = "tracing")]
use prrt_core::types::SequenceNumber;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

// -----------------------------------------------------------------------------
// Tracing
// -----------------------------------------------------------------------------

#[cfg(feature = "tracing")]
pub struct LinuxEncoderTracer<'a> {
    pub outbox: &'a mut EncoderTracingOutbox,
}

#[cfg(feature = "tracing")]
impl<'a> EncoderTracingRecorder for LinuxEncoderTracer<'a> {
    fn record_encoding_job_processed(&mut self, now_nanos: u64, cycle: u8, base_seq: SequenceNumber) {
        self.outbox.encoding_job_processed.push((now_nanos, cycle, base_seq));
    }
}

// -----------------------------------------------------------------------------
// Encoder Thread Runner
// -----------------------------------------------------------------------------

pub struct EncoderRunner {
    core: EncoderCore,
    outbox: EncoderOutbox,
    #[cfg(feature = "tracing")]
    encoder_to_tracer: TracingProducer<EncoderTracingOutbox>,
    
    encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
    encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
    parity_allocator: PacketBufferAllocator
}

impl EncoderRunner {
    pub fn new(
        encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
        encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
        parity_allocator: PacketBufferAllocator,
        #[cfg(feature = "tracing")] encoder_to_tracer: TracingProducer<EncoderTracingOutbox>,
    ) -> Self {
        Self {
            core: EncoderCore::new(),
            outbox: EncoderOutbox::new(),
            encoder_from_sender,
            encoder_to_sender,
            #[cfg(feature = "tracing")]
            encoder_to_tracer,
            parity_allocator,
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();

        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxEncoderTracer { outbox: &mut self.encoder_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;

        // 1. Drain Jobs & Process
        let jobs_iter = core::iter::from_fn(|| self.encoder_from_sender.pop().ok());
        
        self.core.process_encoding_jobs(jobs_iter, now_raw_nanos, &mut self.outbox, &mut self.parity_allocator, tracer);

        // 2. Execute Side-Effects (Push to Sender)
        for (packet, deadline) in self.outbox.parity_packets.drain(..) {            
            if self.encoder_to_sender.push((packet, deadline)).is_err() {
                #[cfg(feature = "tracing")]
                self.encoder_to_tracer.current_tick.encoder_to_sender_drops.push(now_raw_nanos);
            }
        }
        self.outbox.clear();

        #[cfg(feature = "tracing")]
        {
            self.encoder_to_tracer.flush_tick();
        }

        // 3. Abandonment checks
        if self.encoder_from_sender.is_abandoned() || self.encoder_to_sender.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-encoder", PRRT_TICK_DURATION, move |timer| {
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