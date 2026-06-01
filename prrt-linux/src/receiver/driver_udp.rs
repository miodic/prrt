use std::{
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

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

pub struct ReceiverDriver {
    ctx: SharedContext,
    underlying_sock: Arc<UnderlyingSock>,
    send_feedback_queue: Vec<prrt_core::packet::FeedbackPacket>,
    send_block_ack_queue: Vec<prrt_core::packet::BlockAckPacket>,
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
            send_feedback_queue: Vec::new(),
            send_block_ack_queue: Vec::new(),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();
        let now_timestamp = Timestamp::from_raw_micros(now_raw_nanos / 1000);

        let mut datagrams: [Option<TxDatagram>; SOCKET_BATCH_SIZE] = std::array::from_fn(|_| None);
        let mut allocated = 0;

        for i in 0..SOCKET_BATCH_SIZE {
            if let Some(mut d) = self.ctx.rx_allocator.get_tx_buffer() {
                d.head_offset = 0;
                d.set_len(crate::constants::MTU);
                datagrams[i] = Some(d);
                allocated += 1;
            } else {
                break; 
            }
        }

        let mut received_packets = Vec::new();

        if allocated > 0 {
            match self.underlying_sock.receive_batch(&mut datagrams[..allocated]) {
                Ok(num_received) => {
                    for i in 0..num_received {
                        if let Some(datagram) = datagrams[i].take() {
                            let len = datagram.len();
                            if len == 0 { continue; }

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
                                        if let Ok(fb) = prrt_core::packet::FeedbackPacket::from_bytes(&datagram[..len]) {
                                            received_packets.push(ReceivedPacket::Feedback(fb));
                                        }
                                    }
                                    PacketType::BlockAck => {
                                        if let Ok(ba) = prrt_core::packet::BlockAckPacket::from_bytes(&datagram[..len]) {
                                            received_packets.push(ReceivedPacket::BlockAck(ba));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => {
                    eprintln!("FATAL: Receiver encountered IO error: {e}. Shutting down.");
                    terminate.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }

        // Process packets and decoder msgs
        self.ctx.process_network_packets(received_packets.into_iter(), now_raw_nanos, now_timestamp);
        self.ctx.process_decoder_messages();
        self.ctx.dispatch_ipc();

        // Send Feedback
        self.send_feedback_queue.append(&mut self.ctx.outbox.send_feedback);
        self.send_block_ack_queue.append(&mut self.ctx.outbox.send_block_ack);

        if let Err(e) = self.underlying_sock.send_feedback(
            &mut self.send_feedback_queue,
            &mut self.send_block_ack_queue,
        ) {
            match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::Interrupted => {}
                _ => {
                    eprintln!("FATAL: Receiver IO error: {e}. Shutting down.");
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
        spawn_thread_with_timer("PRRT-receiver", PRRT_TICK_DURATION, move |timer| {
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