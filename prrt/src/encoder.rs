pub(crate) mod block_encoder;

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
    encoder::block_encoder::CodeBlock,
    impl_tracer,
    packet::ParityPacket,
    threading::spawn_thread_with_timer,
    types::{ProtocolTime, SequenceNumber, Timestamp},
};

impl_tracer!(EncoderTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    encoder_to_sender_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
});

pub struct Encoder {
    encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
    encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
    tracing: EncoderTracing,
}

impl Encoder {
    pub fn new(
        encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
        encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
    ) -> Self {
        Self {
            encoder_from_sender,
            encoder_to_sender,
            tracing: EncoderTracing::new("PRRT-encoder"),
        }
    }

    fn send_parity(&mut self, parity_packet: ParityPacket, send_deadline: Option<Timestamp>) {
        let parity_base_seqn = parity_packet.base_sequence_number().unwrap();
        self.encoder_to_sender
            .push((parity_packet, send_deadline))
            .unwrap_or_else(|_e| {
                self.tracing
                    .encoder_to_sender_drops
                    .record((ProtocolTime::now_raw_nanos(), parity_base_seqn));
            });
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        // Process encoding jobs from sender
        // TODO: parallelization for multi-core encoding
        // TODO: encode should work on the packet vector directly to avoid a clone
        while let Ok((cycle, block)) = self.encoder_from_sender.pop() {
            // Cycle 0: Immediate transmission (no deadline)
            // Other cycles: Scheduled transmission based on cycle timing
            if cycle == 0 {
                // First cycle - send immediately for minimum latency
                for shard_idx in block.cycle_shard_indices(cycle as usize) {
                    let parity_packet = block.encode_shard(shard_idx);
                    self.send_parity(parity_packet, None);
                }
            } else {
                // Subsequent cycles - calculate send deadline
                // Sender schedules encoding to start before this deadline
                let send_deadline =
                    block.cycle_start_time + (cycle as u64 * block.cycle_interval_us);

                for shard_idx in block.cycle_shard_indices(cycle as usize) {
                    let parity_packet = block.encode_shard(shard_idx);
                    self.send_parity(parity_packet, Some(send_deadline));
                }
            }
        }
        // If any of the channels is abandoned, terminate the socket.
        if self.encoder_from_sender.is_abandoned() || self.encoder_to_sender.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<EncoderTracing> {
        spawn_thread_with_timer("PRRT-encoder", PRRT_TICK_DURATION, move |timer| {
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

            // Return tracing data for diagnostics
            self.tracing
        })
    }
}
