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
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, cache::{PacketBufferAllocator, packet_buffer::PacketBuffer}},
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

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        let now_raw_nanos = ProtocolTime::now_raw_nanos();
        let now_timestamp = Timestamp::from_raw_micros(now_raw_nanos / 1000);

        // DTLS uses PacketBuffers for bridging the ring channels
        let mut buffers = core::array::from_fn(|_| PacketBuffer::new());
        let mut received_packets = Vec::new();

        match self.underlying_sock.receive_batch(&mut buffers) {
            Ok((count, sizes)) => {
                for i in 0..count {
                    let len = sizes[i];
                    if len == 0 { continue; }

                    let datagram = &buffers[i].bytes[..len];
                    let pt_byte = datagram[0] & 0b00000011;
                    
                    if let Ok(pt) = PacketType::from_u8(pt_byte) {
                        match pt {
                            PacketType::Source | PacketType::Parity => {
                                if let Some(mut dgram) = self.ctx.rx_allocator.get_tx_buffer() {
                                    dgram.head_offset = 0;
                                    dgram.set_len(len);
                                    
                                    // Copy
                                    dgram[..].copy_from_slice(datagram);
                                    
                                    match pt {
                                        PacketType::Source => {
                                            if let Ok(sp) = prrt_core::packet::SourcePacket::from_datagram(dgram) {
                                                received_packets.push(ReceivedPacket::Source(sp));
                                            }
                                        }
                                        PacketType::Parity => {
                                            if let Ok(pp) = prrt_core::packet::ParityPacket::from_datagram(dgram) {
                                                received_packets.push(ReceivedPacket::Parity(pp));
                                            }
                                        }
                                        _ => unreachable!(),
                                    }
                                }
                            }
                            PacketType::Feedback => {
                                if let Ok(fb) = prrt_core::packet::FeedbackPacket::from_bytes(datagram) {
                                    received_packets.push(ReceivedPacket::Feedback(fb));
                                }
                            }
                            PacketType::BlockAck => {
                                if let Ok(ba) = prrt_core::packet::BlockAckPacket::from_bytes(datagram) {
                                    received_packets.push(ReceivedPacket::BlockAck(ba));
                                }
                            }
                        }
                    }
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(_) => {
                terminate.store(true, Ordering::Relaxed);
                return;
            }
        }

        // Process packets and decoder msgs
        self.ctx.process_network_packets(received_packets.into_iter(), now_raw_nanos, now_timestamp);
        self.ctx.process_decoder_messages();
        self.ctx.dispatch_ipc();

        // In DTLS, send_feedback goes directly back over the underlying Sock's internal ring buffer
        for mut fb in self.ctx.outbox.send_feedback.drain(..) {
            fb.set_t2(ProtocolTime::now()).unwrap();
            let _ = self.underlying_sock._send(&fb.bytes);
        }

        for ba in self.ctx.outbox.send_block_ack.drain(..) {
            let _ = self.underlying_sock._send(&ba.bytes);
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