use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};
use io_uring::{opcode, types, IoUring, squeue::Flags};

use prrt_core::{
    model::ChannelDelayModel,
    packet::{DataPacket, PacketType},
    receiver::{ReceivedPacket, ReceiverCore, ReceiverOutbox},
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, cache::{PacketBufferAllocator, TxDatagram}},
};

use crate::{
    constants::{PRRT_TICK_DURATION, SOCKET_BATCH_SIZE},
    protocol_time::{ClockState, ProtocolTime},
    socket::UnderlyingSock,
    threading::spawn_thread_with_timer,
};

#[cfg(feature = "tracing")]
use prrt_core::receiver::ReceiverTracingOutbox;
#[cfg(feature = "tracing")]
use crate::tracing_linux::TracingProducer;

use super::common::SharedContext;

const TIMEOUT_USER_DATA: u64 = u64::MAX;
const PROVIDE_USER_DATA: u64 = 0; 
const RING_ENTRIES: u32 = 4096;
const BGID: u16 = 1;
const SQPOLL_IDLE_TIMEOUT_MS: u32 = 5;

enum Operation {
    Recv,
    Feedback(prrt_core::packet::FeedbackPacket),
    BlockAck(prrt_core::packet::BlockAckPacket),
}

pub struct ReceiverDriver {
    ctx: SharedContext,
    underlying_sock: Arc<UnderlyingSock>,
}

impl ReceiverDriver {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        underlying_sock: Arc<UnderlyingSock>,
        receiver_to_decoder: Producer<DataPacket>,
        #[cfg(feature = "tracing")] receiver_to_tracer: TracingProducer<ReceiverTracingOutbox>,
        receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
        sender_delay_model: Arc<ChannelDelayModel>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
        receiver_delivery_count: Arc<AtomicU64>,
        sender_e2e_plr: Arc<AtomicU32>,
        sender_channel_plr: Arc<AtomicU32>,
        undelivered_count: Arc<AtomicU64>,
        protocol_clock_sync_state: Arc<ClockState>,
        rx_allocator: PacketBufferAllocator,
    ) -> Self {
        let ctx = SharedContext {
            core: ReceiverCore::new(),
            outbox: ReceiverOutbox::new(),
            receiver_to_decoder,
            receiver_from_decoder,
            sender_delay_model,
            sender_seqn_store,
            receiver_delivery_count,
            sender_e2e_plr,
            sender_channel_plr,
            undelivered_count,
            protocol_clock_sync_state,
            rx_allocator,
            #[cfg(feature = "tracing")]
            receiver_to_tracer,
        };

        Self {
            ctx,
            underlying_sock,
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-receiver", PRRT_TICK_DURATION, move |timer| {
            use std::os::unix::io::AsRawFd;
            
            let mut builder = io_uring::IoUring::builder();
            builder.setup_single_issuer();

            #[cfg(feature = "io_uring_sqpoll")]
            {
                builder.setup_sqpoll(SQPOLL_IDLE_TIMEOUT_MS);
            }

            #[cfg(not(feature = "io_uring_sqpoll"))]
            {
                builder.setup_coop_taskrun().setup_taskrun_flag().setup_defer_taskrun();
            }

            let mut ring: IoUring = builder.build(RING_ENTRIES).expect("Failed to build io_uring");
            let fd = types::Fd(self.underlying_sock.as_raw_fd());
            let timer_fd = types::Fd(timer.as_raw_fd());
            
            let mut in_flight = HashMap::<u64, Operation>::new();
            let mut kernel_owned_buffers = HashMap::<u16, TxDatagram>::new();
            
            let mut user_data_counter = 1u64;
            let mut active_recv_ops = 0;
            let mut timer_buf: u64 = 0;
            let mut timer_active = false;
            let mut received_packets = Vec::with_capacity(SOCKET_BATCH_SIZE);
            
            const TARGET_KERNEL_BUFFERS: usize = 512;

            loop {
                if terminate.load(Ordering::Relaxed) { break; }

                let mut sq = ring.submission();

                // 1. Restock ProvideBuffers
                while kernel_owned_buffers.len() < TARGET_KERNEL_BUFFERS {
                    if sq.is_full() { break; }
                    
                    if let Some(mut datagram) = self.ctx.rx_allocator.get_tx_buffer() {
                        datagram.head_offset = 0;
                        let bid = datagram.index() as u16; 
                        let ptr = datagram.as_mut_ptr();
                        let len = datagram.capacity() as i32;

                        let sqe = opcode::ProvideBuffers::new(ptr, len, 1, BGID, bid)
                            .build().user_data(PROVIDE_USER_DATA);

                        unsafe { let _ = sq.push(&sqe); }
                        kernel_owned_buffers.insert(bid, datagram);
                    } else {
                        break;
                    }
                }

                // 2. Queue Recv Ops
                while active_recv_ops < 256 {
                    if sq.is_full() { break; }
                    
                    user_data_counter = user_data_counter.wrapping_add(1);
                    if user_data_counter == PROVIDE_USER_DATA { user_data_counter = user_data_counter.wrapping_add(1); }
                    if user_data_counter == TIMEOUT_USER_DATA { user_data_counter = user_data_counter.wrapping_add(1); }

                    let sqe = opcode::Recv::new(fd, std::ptr::null_mut(), crate::constants::MTU as u32)
                        .buf_group(BGID).build().flags(Flags::BUFFER_SELECT).user_data(user_data_counter);

                    unsafe { let _ = sq.push(&sqe); }
                    in_flight.insert(user_data_counter, Operation::Recv);
                    active_recv_ops += 1;
                }

                // 3. Queue Timer Read
                if !timer_active && !sq.is_full() {
                    let sqe = opcode::Read::new(timer_fd, &mut timer_buf as *mut _ as *mut u8, 8)
                        .build().user_data(TIMEOUT_USER_DATA);
                    unsafe { let _ = sq.push(&sqe); }
                    timer_active = true;
                }
                
                sq.sync();
                drop(sq);
                #[cfg(feature = "io_uring_sqpoll")]
                ring.submitter().submit().unwrap();
            
                #[cfg(not(feature = "io_uring_sqpoll"))]
                ring.submitter().submit_and_wait(1).unwrap();

                let mut timer_fired = false;
                let mut cq = ring.completion();

                // 4. Reap Completions
                while let Some(cqe) = cq.next() {
                    let ud = cqe.user_data();
                    let res = cqe.result();
                    let flags = cqe.flags();

                    if ud == PROVIDE_USER_DATA { continue; }

                    if ud == TIMEOUT_USER_DATA {
                        timer_active = false;
                        if res == 8 { timer_fired = true; }
                        continue;
                    }

                    let consumed_bid = io_uring::cqueue::buffer_select(flags);

                    if let Some(op) = in_flight.remove(&ud) {
                        match op {
                            Operation::Recv => {
                                active_recv_ops -= 1;
                                if let Some(bid) = consumed_bid {
                                    if let Some(mut datagram) = kernel_owned_buffers.remove(&bid) {
                                        if res > 0 {
                                            datagram.set_len(res as usize);
                                            let pt_byte = datagram[0] & 0b00000011;
                                            
                                            if let Ok(pt) = PacketType::from_u8(pt_byte) {
                                                match pt {
                                                    PacketType::Source => {
                                                        if let Ok(sp) = prrt_core::packet::SourcePacket::from_datagram(datagram) {
                                                            received_packets.push(ReceivedPacket::Source(sp));
                                                        }
                                                    }
                                                    PacketType::Parity => {
                                                        if let Ok(pp) = prrt_core::packet::ParityPacket::from_datagram(datagram) {
                                                            received_packets.push(ReceivedPacket::Parity(pp));
                                                        }
                                                    }
                                                    PacketType::Feedback => {
                                                        if let Ok(fb) = prrt_core::packet::FeedbackPacket::from_bytes(&datagram) {
                                                            received_packets.push(ReceivedPacket::Feedback(fb));
                                                        }
                                                    }
                                                    PacketType::BlockAck => {
                                                        if let Ok(ba) = prrt_core::packet::BlockAckPacket::from_bytes(&datagram) {
                                                            received_packets.push(ReceivedPacket::BlockAck(ba));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Operation::Feedback(_) | Operation::BlockAck(_) => {}
                        }
                    }
                }
                drop(cq);

                if timer_fired {
                    self.process_tick(
                        &mut received_packets,
                        &mut ring,
                        fd,
                        &mut in_flight,
                        &mut user_data_counter
                    );
                }
            }
        })
    }

    fn process_tick(
        &mut self,
        received_packets: &mut Vec<ReceivedPacket>,
        ring: &mut IoUring,
        fd: types::Fd,
        in_flight: &mut HashMap<u64, Operation>,
        user_data_counter: &mut u64,
    ) {
        let now_nanos = ProtocolTime::now_raw_nanos();
        let now_timestamp = Timestamp::from_raw_micros(now_nanos / 1000);

        self.ctx.process_network_packets(received_packets.drain(..), now_nanos, now_timestamp);
        self.ctx.process_decoder_messages();
        self.ctx.dispatch_ipc();

        // Flush outbound Feedback/Acks via direct `opcode::Send`
        let mut sq = ring.submission();
            
        for mut fb in self.ctx.outbox.send_feedback.drain(..) {
            fb.set_t2(ProtocolTime::now()).unwrap();

            *user_data_counter = user_data_counter.wrapping_add(1);
            if *user_data_counter == PROVIDE_USER_DATA { *user_data_counter = user_data_counter.wrapping_add(1); }
            if *user_data_counter == TIMEOUT_USER_DATA { *user_data_counter = user_data_counter.wrapping_add(1); }
            
            in_flight.insert(*user_data_counter, Operation::Feedback(fb));
            
            if let Some(Operation::Feedback(stable_fb)) = in_flight.get(user_data_counter) {
                let sqe = opcode::Send::new(fd, stable_fb.bytes.as_ptr(), stable_fb.bytes.len() as u32)
                    .build().user_data(*user_data_counter);
                    
                unsafe {
                    if sq.push(&sqe).is_err() { in_flight.remove(user_data_counter); }
                }
            }
        }

        for ba in self.ctx.outbox.send_block_ack.drain(..) {
            *user_data_counter = user_data_counter.wrapping_add(1);
            if *user_data_counter == PROVIDE_USER_DATA { *user_data_counter = user_data_counter.wrapping_add(1); }
            if *user_data_counter == TIMEOUT_USER_DATA { *user_data_counter = user_data_counter.wrapping_add(1); }
            
            in_flight.insert(*user_data_counter, Operation::BlockAck(ba));
            
            if let Some(Operation::BlockAck(stable_ba)) = in_flight.get(user_data_counter) {
                let sqe = opcode::Send::new(fd, stable_ba.bytes.as_ptr(), stable_ba.bytes.len() as u32)
                    .build().user_data(*user_data_counter);
                    
                unsafe {
                    if sq.push(&sqe).is_err() { in_flight.remove(user_data_counter); }
                }
            }
        }
        sq.sync();
        self.ctx.outbox.clear();
    }
}