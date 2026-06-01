use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};
use io_uring::{opcode, types, IoUring};

use prrt_core::{
    encoder::block_encoder::CodeBlock, 
    packet::{parity::ParityPacket, source::SourcePacket}, 
    sender::{SenderCore, SenderOutbox, SourcePacketOrBlock}, 
    types::{AtomicSequenceNumberStore, Timestamp}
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

const RING_ENTRIES: u32 = 4096;
const TIMEOUT_USER_DATA: u64 = u64::MAX - 2;
const SQPOLL_IDLE_TIMEOUT_MS: u32 = 5;

enum InFlight {
    Source(Arc<SourcePacket>),
    Parity(ParityPacket),
}

pub struct SenderDriver {
    ctx: SharedContext,
    underlying_sock: Arc<UnderlyingSock>,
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
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-sender", PRRT_TICK_DURATION, move |timer| {
            use std::os::unix::io::AsRawFd;

            let mut builder = io_uring::IoUring::builder();
            builder.setup_single_issuer();

            #[cfg(feature = "io_uring_sqpoll")]
            {
                builder.setup_sqpoll(SQPOLL_IDLE_TIMEOUT_MS);
            }

            #[cfg(not(feature = "io_uring_sqpoll"))]
            {
                builder
                    .setup_coop_taskrun()
                    .setup_taskrun_flag()
                    .setup_defer_taskrun();
            }

            let mut ring: IoUring = builder
                .build(RING_ENTRIES)
                .expect("Failed to build io_uring");

            let fd = types::Fd(self.underlying_sock.as_raw_fd());
            let timer_fd = types::Fd(timer.as_raw_fd());
            
            let mut in_flight: Vec<Option<InFlight>> = (0..RING_ENTRIES as usize).map(|_| None).collect();
            let mut free_indices: Vec<usize> = (0..RING_ENTRIES as usize).rev().collect();

            let mut timer_buf: u64 = 0;
            let mut timer_active = false;

            loop {
                if !timer_active {
                    let mut sq = ring.submission();
                    let sqe = opcode::Read::new(timer_fd, &mut timer_buf as *mut _ as *mut u8, 8)
                        .build()
                        .user_data(TIMEOUT_USER_DATA);
                    
                    unsafe { 
                        if sq.push(&sqe).is_ok() {
                            timer_active = true;
                        } 
                    }
                    sq.sync();
                    drop(sq); 
                }

                #[cfg(feature = "io_uring_sqpoll")]
                ring.submitter().submit().unwrap();
            
                #[cfg(not(feature = "io_uring_sqpoll"))]
                ring.submitter().submit_and_wait(1).unwrap();

                let mut timer_fired = false;
                let mut cq = ring.completion();
                
                while let Some(cqe) = cq.next() {
                    let user_data = cqe.user_data();
                    let res = cqe.result();

                    if user_data == TIMEOUT_USER_DATA {
                        timer_active = false;
                        if res == 8 { timer_fired = true; }
                    } else {
                        let idx = user_data as usize;
                        if idx < in_flight.len() && in_flight[idx].is_some() {
                            in_flight[idx] = None;
                            free_indices.push(idx);
                        }
                    }
                }
                drop(cq); 

                if terminate.load(Ordering::Relaxed) { break; }

                if timer_fired {
                    self.task(&terminate, &mut ring, fd, &mut in_flight, &mut free_indices);
                }
            }
        })
    }

    fn task(
        &mut self,
        terminate: &Arc<AtomicBool>,
        ring: &mut IoUring,
        fd: types::Fd,
        in_flight: &mut Vec<Option<InFlight>>,
        free_indices: &mut Vec<usize>,
    ) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();
        let current_micros = now_raw_nanos / 1_000;
        let now = Timestamp::from_raw_micros(current_micros);

        // 1. Process Core Lifecycle
        self.ctx.process_inputs_and_tick(now_raw_nanos, now);

        // 2. Dispatch IPC
        self.ctx.dispatch_ipc();

        // 3. Dispatch OS network IO outbox via io_uring
        {
            let mut sq = ring.submission();
            
            for packet in self.ctx.outbox.send_source.drain(..) {
                if let Some(idx) = free_indices.pop() {
                    unsafe {
                        let ptr = Arc::as_ptr(&packet) as *mut SourcePacket;
                        (*ptr).set_t0(now).unwrap();
                    }

                    in_flight[idx] = Some(InFlight::Source(packet));
                    
                    if let Some(InFlight::Source(stable_packet)) = &in_flight[idx] {
                        let buf_ptr = stable_packet.datagram.as_ptr();
                        let buf_len = stable_packet.datagram.len() as u32;
                        
                        let sqe = opcode::Send::new(fd, buf_ptr, buf_len)
                            .build()
                            .user_data(idx as u64);
                        
                        if unsafe { sq.push(&sqe) }.is_err() {
                            in_flight[idx] = None;
                            free_indices.push(idx);
                            break;
                        } 
                    }
                } else {
                    eprintln!("[TX] WARNING: No free io_uring slots, dropping Source packet");
                    break;
                }
            }

            for packet in self.ctx.outbox.send_parity.drain(..) {
                if let Some(idx) = free_indices.pop() {
                    in_flight[idx] = Some(InFlight::Parity(packet));
                    
                    if let Some(InFlight::Parity(stable_packet)) = &in_flight[idx] {
                        let buf_ptr = stable_packet.datagram.as_ptr();
                        let buf_len = stable_packet.datagram.len() as u32;
                        
                        let sqe = opcode::Send::new(fd, buf_ptr, buf_len)
                            .build()
                            .user_data(idx as u64);
                        
                        if unsafe { sq.push(&sqe) }.is_err() {
                            in_flight[idx] = None;
                            free_indices.push(idx);
                            break;
                        }
                    }
                } else {
                    eprintln!("[TX] WARNING: No free io_uring slots, dropping Parity packet");
                    break;
                }
            }
            sq.sync();
        }
        
        self.ctx.outbox.clear();

        if self.ctx.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }
}