use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

use prrt_core::{
    decoder::{DecoderCore, DecoderOutbox}, packet::SourcePacket, receive_store::block_decoder::BlockDecoder, types::{SequenceNumber, cache::{GlobalBufferPool, PacketBufferAllocator}}
};

use crate::{
    constants::PRRT_TICK_DURATION, protocol_time::ProtocolTime, threading::spawn_thread_with_timer
};

#[cfg(feature = "tracing")]
use prrt_core::decoder::{DecoderTracingOutbox, DecoderTracingRecorder};
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

// -----------------------------------------------------------------------------
// Tracing
// -----------------------------------------------------------------------------

#[cfg(feature = "tracing")]
pub struct LinuxDecoderTracer<'a> {
    pub outbox: &'a mut DecoderTracingOutbox,
}

#[cfg(feature = "tracing")]
impl<'a> DecoderTracingRecorder for LinuxDecoderTracer<'a> {
    fn record_block_decoded(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8) {
        self.outbox.block_decoded.push((now_nanos, base_seq, k));
    }
}

// -----------------------------------------------------------------------------
// Decoder Thread Runner
// -----------------------------------------------------------------------------

pub struct DecoderRunner {
    core: DecoderCore,
    outbox: DecoderOutbox,
    #[cfg(feature = "tracing")]
    decoder_to_tracer: TracingProducer<DecoderTracingOutbox>,

    decoder_from_receive_store: Consumer<(BlockDecoder, SequenceNumber, u8)>,
    decoder_to_receive_store: Producer<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
}

impl DecoderRunner {
    pub fn new(
        decoder_from_receive_store: Consumer<(BlockDecoder, SequenceNumber, u8)>,
        decoder_to_receive_store: Producer<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>,
        #[cfg(feature = "tracing")] decoder_to_tracer: TracingProducer<DecoderTracingOutbox>,
    ) -> Self {
        Self {
            core: DecoderCore::new(),
            outbox: DecoderOutbox::new(),
            #[cfg(feature = "tracing")]
            decoder_to_tracer,
            decoder_from_receive_store,
            decoder_to_receive_store,
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();

        #[cfg(feature = "tracing")]
        let mut linux_tracer = LinuxDecoderTracer { outbox: &mut self.decoder_to_tracer.current_tick };
        #[cfg(feature = "tracing")]
        let tracer = &mut linux_tracer;

        #[cfg(not(feature = "tracing"))]
        let mut empty_tracer = ();
        #[cfg(not(feature = "tracing"))]
        let tracer = &mut empty_tracer;

        // 1. Drain Jobs & Process via Core
        let jobs_iter = core::iter::from_fn(|| self.decoder_from_receive_store.pop().ok());

        self.core.process_decoding_jobs(jobs_iter, now_raw_nanos, &mut self.outbox, tracer);

        // 2. Dispatch decoded packets back to the Receive Store
        for result in self.outbox.decoded_blocks.drain(..) {
            #[cfg(feature = "tracing")]
            let seq = result.1;

            if self.decoder_to_receive_store.push(result).is_err() {
                #[cfg(feature = "tracing")]
                self.decoder_to_tracer.current_tick.decoder_to_receive_store_drops.push((now_raw_nanos, seq));
            }
        }
        self.outbox.clear();

        #[cfg(feature = "tracing")]
        {
            self.decoder_to_tracer.flush_tick();
        }
        
        // 3. Abandonment checks
        if self.decoder_from_receive_store.is_abandoned()
            || self.decoder_to_receive_store.is_abandoned()
        {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-decoder", PRRT_TICK_DURATION, move |timer| {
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