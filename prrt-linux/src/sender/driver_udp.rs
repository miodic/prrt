use std::{
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};
use prrt_core::{
    encoder::block_encoder::CodeBlock,
    packet::{parity::ParityPacket, source::SourcePacket},
    sender::{SenderCore, SenderOutbox, SourcePacketOrBlock},
    types::{AtomicSequenceNumberStore, Timestamp},
};

use crate::{
    constants::PRRT_TICK_DURATION, 
    protocol_time::ProtocolTime, 
    socket::UnderlyingSock, 
    threading::spawn_thread_with_timer
};

#[cfg(feature = "tracing")]
use prrt_core::sender::SenderTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

use super::common::SharedContext;

pub struct SenderDriver {
    ctx: SharedContext,
    underlying_sock: Arc<UnderlyingSock>,
    send_source_queue: Vec<Arc<SourcePacket>>,
    send_parity_queue: Vec<ParityPacket>,
}

impl SenderDriver {
    pub fn new(
        sender_from_controller: Consumer<SourcePacketOrBlock>,
        sender_from_encoder: Consumer<(ParityPacket, Option<Timestamp>)>,
        sender_to_encoder: Producer<(u8, Arc<CodeBlock>)>,
        #[cfg(feature = "tracing")] sender_to_tracer: TracingProducer<SenderTracingOutbox>,
        underlying_sock: Arc<UnderlyingSock>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    ) -> Self {
        let ctx = SharedContext {
            core: SenderCore::new(ProtocolTime::now()),
            outbox: SenderOutbox::new(),
            sender_seqn_store,
            sender_from_controller,
            sender_to_encoder,
            sender_from_encoder,
            #[cfg(feature = "tracing")]
            sender_to_tracer,
        };

        Self {
            ctx,
            underlying_sock,
            send_source_queue: Vec::new(),
            send_parity_queue: Vec::new(),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos(); 
        let current_micros = now_raw_nanos / 1_000;
        let now = Timestamp::from_raw_micros(current_micros);

        // 1. Process Core Lifecycle
        self.ctx.process_inputs_and_tick(now_raw_nanos, now);

        // 2. Queue Networking Actions
        self.send_source_queue.append(&mut self.ctx.outbox.send_source);
        self.send_parity_queue.append(&mut self.ctx.outbox.send_parity);

        // 3. Dispatch IPC
        self.ctx.dispatch_ipc();

        // 4. Batch-send to the OS socket
        if let Err(e) = self.underlying_sock.send_packets(
            &mut self.send_source_queue,
            &mut self.send_parity_queue,
        ) {
            match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::Interrupted => (),
                _ => {
                    eprintln!("FATAL: Sender encountered IO error: {e}. Shutting down.");
                    terminate.store(true, Ordering::Relaxed);
                }
            }
        }

        self.ctx.outbox.clear();
        
        if self.ctx.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-sender", PRRT_TICK_DURATION, move |timer| {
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