use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

use crate::{
    constants::{PRRT_TICK_DURATION, TRACE_BUFFER_SIZE_PARITY_MESSAGES, TRACE_BUFFER_SIZE_POLLING},
    impl_tracer,
    packet::application::ApplicationPacket,
    receive_store::block_decoder::BlockDecoder,
    threading::spawn_thread_with_timer,
    types::{ProtocolTime, SequenceNumber},
};

impl_tracer!(DecoderTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    decoder_to_receive_store_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
});

pub struct Decoder {
    decoder_from_receive_store: Consumer<(BlockDecoder, SequenceNumber, u8)>,
    decoder_to_receive_store: Producer<(Vec<(usize, ApplicationPacket)>, SequenceNumber, u8)>,
    tracing: DecoderTracing,
}

impl Decoder {
    pub fn new(
        decoder_from_receive_store: Consumer<(BlockDecoder, SequenceNumber, u8)>,
        decoder_to_receive_store: Producer<(Vec<(usize, ApplicationPacket)>, SequenceNumber, u8)>,
    ) -> Self {
        Self {
            decoder_from_receive_store,
            decoder_to_receive_store,
            tracing: DecoderTracing::new("PRRT-encoder"),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        // Process encoding jobs from sender
        // TODO: parallelization for multi-core encoding
        // TODO: encode should work on the packet vector directly to avoid a clone
        while let Ok((block_decoder, base_seqn, k)) = self.decoder_from_receive_store.pop() {
            let decoded = match block_decoder.decode() {
                Ok(decoded) => decoded,
                Err(_) => vec![],
            };
            self.decoder_to_receive_store
                .push((decoded, base_seqn, k))
                .unwrap_or_else(|_e| {
                    self.tracing
                        .decoder_to_receive_store_drops
                        .record((ProtocolTime::now_raw_nanos(), base_seqn));
                });
        }
        // If any of the channels is abandoned, terminate the socket.
        if self.decoder_from_receive_store.is_abandoned()
            || self.decoder_to_receive_store.is_abandoned()
        {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<DecoderTracing> {
        spawn_thread_with_timer("PRRT-decoder", PRRT_TICK_DURATION, move |timer| {
            // Main encoding loop - controlled by timer ticks
            loop {
                // Wait for next tick
                let _count = timer.read();

                // Execute encoding task with tracing
                self.tracing
                    .task_start
                    .record(ProtocolTime::now_raw_nanos());

                self.task(&terminate);

                self.tracing.task_end.record(ProtocolTime::now_raw_nanos());

                if terminate.load(Ordering::Relaxed) {
                    // Thread is shutting down
                    break;
                }
            }

            // Return tracing data
            self.tracing
        })
    }
}
