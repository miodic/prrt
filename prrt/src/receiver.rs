use crate::{
    constants::{
        PRRT_TICK_DURATION, RX_WINDOW_CAPACITY, SOCKET_BATCH_SIZE,
        TRACE_BUFFER_SIZE_PARITY_MESSAGES, TRACE_BUFFER_SIZE_POLLING,
        TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    },
    impl_tracer,
    model::{ChannelDelayModel, channel_plr_model::ChannelPlrEstimator},
    packet::{
        BlockAckPacket, DataPacket, FeedbackPacket, PacketType, ParityPacket, Probability32,
        SourcePacket, packet_buffer::PacketBuffer,
    },
    threading::spawn_thread_with_timer,
    types::{
        AtomicSequenceNumberStore, ProtocolTime, SequenceNumber, Timestamp, socket::UnderlyingSock,
    },
};

use std::{
    collections::VecDeque,
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

impl_tracer!(ReceiverTracing {
    task_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    task_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    source_packet_received: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    parity_packet_received: (u64, SequenceNumber, u8, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
    feedback_packet_received: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    block_ack_packet_received: (u64, SequenceNumber, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
    feedback_packet_send: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    block_ack_packet_send: (u64, SequenceNumber, u8) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
    receive_batch_start: u64 = TRACE_BUFFER_SIZE_POLLING,
    receive_batch_end: u64 = TRACE_BUFFER_SIZE_POLLING,
    receiver_to_decoder_source_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_SOURCE_MESSAGES,
    receiver_to_decoder_parity_drops: (u64, SequenceNumber) = TRACE_BUFFER_SIZE_PARITY_MESSAGES,
});

pub struct Receiver {
    underlying_sock: Arc<UnderlyingSock>,
    receiver_to_decoder: Producer<DataPacket>,
    receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
    sender_delay_model: Arc<ChannelDelayModel>,
    channel_plr_model: ChannelPlrEstimator<{ RX_WINDOW_CAPACITY as usize / usize::BITS as usize }>, // default 1024 bits ~ 20ms@20us Packet interval
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    receive_buffers: VecDeque<PacketBuffer>,
    send_feedback_queue: VecDeque<FeedbackPacket>,
    send_block_ack_queue: VecDeque<BlockAckPacket>,
    receiver_delivery_count: Arc<AtomicU64>,
    sender_e2e_plr: Arc<AtomicU32>,
    sender_channel_plr: Arc<AtomicU32>,
    undelivered_count: Arc<AtomicU64>,
    local_channel_plr: f64,

    tracing: ReceiverTracing,
}

impl Receiver {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        underlying_sock: Arc<UnderlyingSock>,
        receiver_to_decoder: Producer<DataPacket>,
        receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
        sender_delay_model: Arc<ChannelDelayModel>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
        receiver_delivery_count: Arc<AtomicU64>,
        sender_e2e_plr: Arc<AtomicU32>,
        sender_channel_plr: Arc<AtomicU32>,
        undelivered_count: Arc<AtomicU64>,
    ) -> Self {
        Self {
            underlying_sock,
            receiver_to_decoder,
            receiver_from_decoder,
            sender_delay_model,
            channel_plr_model: ChannelPlrEstimator::new(),
            sender_seqn_store,
            receive_buffers: VecDeque::with_capacity(SOCKET_BATCH_SIZE),
            send_feedback_queue: VecDeque::new(),
            send_block_ack_queue: VecDeque::new(),
            receiver_delivery_count,
            sender_e2e_plr,
            sender_channel_plr,
            undelivered_count,
            local_channel_plr: 0.0,
            tracing: ReceiverTracing::new("PRRT-receiver"),
        }
    }

    fn task(&mut self, terminate: &Arc<AtomicBool>) {
        // 1. Receive packets from the network
        self.tracing
            .receive_batch_start
            .record(ProtocolTime::now_raw_nanos());

        loop {
            // Ensure we have at least SOCKET_BATCH_SIZE receive buffers
            while self.receive_buffers.len() < SOCKET_BATCH_SIZE {
                self.receive_buffers.push_back(PacketBuffer::new());
            }
            let mut buffers: [PacketBuffer; SOCKET_BATCH_SIZE] =
                std::array::from_fn(|_| self.receive_buffers.pop_front().unwrap());

            match self.underlying_sock.receive_batch(&mut buffers) {
                Ok((_receive_count, received_bytes)) => {
                    // consume buffers
                    for (buffer, &len) in buffers.into_iter().zip(received_bytes.iter()) {
                        if len == 0 {
                            // no bytes were written, reuse the buffer.
                            self.receive_buffers.push_back(buffer);
                            continue;
                        }
                        // Process the received buffer.
                        match buffer.packet_type().unwrap() {
                            PacketType::Source => {
                                // construct SourcePacket by consuming buffer
                                let mut bytes: Vec<u8> = (buffer.bytes as Box<[u8]>).into_vec();
                                bytes.truncate(len);
                                if let Ok(source_packet) = SourcePacket::from_bytes(bytes) {
                                    let source_sequence_number = source_packet.seq().unwrap();

                                    let now = ProtocolTime::now_raw_nanos();
                                    self.tracing
                                        .source_packet_received
                                        .record((now, source_sequence_number));

                                    self.channel_plr_model
                                        .update_packet(now, source_sequence_number);

                                    // Generate ack from the source packet and enqueue it for batch-sending.
                                    // 1. compute e2e erasure rate and convert it into a u32:
                                    let receiver_delivery_count =
                                        self.receiver_delivery_count.load(Ordering::Relaxed);
                                    let receiver_loss_count =
                                        self.undelivered_count.load(Ordering::Relaxed);
                                    let e2e_plr = receiver_loss_count as f64
                                        / (receiver_delivery_count + receiver_loss_count) as f64;

                                    let mut feedback = source_packet.ack();
                                    feedback.set_e2e_plr(e2e_plr.into()).unwrap();
                                    feedback
                                        .set_channel_plr(self.local_channel_plr.into())
                                        .unwrap();
                                    self.send_feedback_queue.push_back(feedback);

                                    // Send source packet to decoder
                                    self.receiver_to_decoder
                                        .push(DataPacket::SourcePacket(source_packet))
                                        .unwrap_or_else(|_e| {
                                            self.tracing.receiver_to_decoder_source_drops.record((
                                                ProtocolTime::now_raw_nanos(),
                                                source_sequence_number,
                                            ));
                                        });
                                };
                            }
                            PacketType::Parity => {
                                // construct ParityPacket by consuming buffer
                                let mut bytes: Vec<u8> = (buffer.bytes as Box<[u8]>).into_vec();
                                bytes.truncate(len);
                                if let Ok(parity_packet) = ParityPacket::from_bytes(bytes) {
                                    let parity_packet_base_seqn =
                                        parity_packet.base_sequence_number().unwrap();

                                    if parity_packet.bytes.len() < 2 + ParityPacket::PACKET_HEADER_BYTES {
                                        // packet cannot be a valid parity packet, early reject
                                        continue;
                                    }
                                    
                                    self.tracing.parity_packet_received.record((
                                        ProtocolTime::now_raw_nanos(),
                                        parity_packet_base_seqn,
                                        parity_packet.block_k().unwrap().into(),
                                        parity_packet.block_index().unwrap().into(),
                                    ));

                                    // Send parity packet to decoder
                                    self.receiver_to_decoder
                                        .push(DataPacket::ParityPacket(parity_packet))
                                        .unwrap_or_else(|_e| {
                                            self.tracing.receiver_to_decoder_parity_drops.record((
                                                ProtocolTime::now_raw_nanos(),
                                                parity_packet_base_seqn,
                                            ));
                                        });
                                }
                            }
                            PacketType::Feedback => {
                                // construct FeedbackPacket without consuming the buffer.
                                if let Ok(feedback_packet) =
                                    FeedbackPacket::from_bytes(buffer.bytes.as_ref())
                                {
                                    // handle feedback
                                    let t3 = Timestamp::now();
                                    let t0 = feedback_packet.t0().unwrap();
                                    let t1 = feedback_packet.t1().unwrap();
                                    let t2 = feedback_packet.t2().unwrap();

                                    let forward_delay: u64 = t0.forward_difference(t1); // t1 - t0
                                    let backward_delay: u64 = t2.forward_difference(t3); // t3 - t2

                                    let rtt_micros: u64 = forward_delay + backward_delay;

                                    let clock_offset_micros: i64 =
                                        (forward_delay as i64 - backward_delay as i64) / 2;

                                    let seqn: SequenceNumber =
                                        feedback_packet.ack_sequence_number().unwrap();
                                    let e2e_plr: Probability32 = feedback_packet.e2e_plr().unwrap();
                                    let channel_plr: Probability32 =
                                        feedback_packet.channel_plr().unwrap();

                                    self.tracing
                                        .feedback_packet_received
                                        .record((ProtocolTime::now_raw_nanos(), seqn));

                                    ProtocolTime::update(clock_offset_micros, 0, t3.micros());
                                    self.sender_seqn_store.set(seqn.into());
                                    self.sender_delay_model.update(rtt_micros);
                                    self.sender_e2e_plr.store(e2e_plr.value, Ordering::Relaxed);
                                    self.sender_channel_plr
                                        .store(channel_plr.value, Ordering::Relaxed);
                                }
                                // Re-use the buffer
                                self.receive_buffers.push_back(buffer);
                            }
                            PacketType::BlockAck => {
                                // construct BlockAckPacket without consuming the buffer.
                                if let Ok(block_ack_packet) =
                                    BlockAckPacket::from_bytes(buffer.bytes.as_ref())
                                {
                                    // handle block-acknowledgment
                                    let seqn = block_ack_packet.ack_sequence_number().unwrap();
                                    let k: u8 = block_ack_packet.k().unwrap().into();

                                    self.tracing.block_ack_packet_received.record((
                                        ProtocolTime::now_raw_nanos(),
                                        seqn,
                                        k,
                                    ));

                                    self.sender_seqn_store
                                        .set_range(seqn.into(), usize::from(seqn) + k as usize);
                                }
                                // Re-use the buffer
                                self.receive_buffers.push_back(buffer);
                            }
                        };
                    }
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                    // Nothing to receive, break out of the receiving loop.
                    break;
                }
                Err(e) => {
                    eprintln!(
                        "FATAL: Receiver encountered IO error on underlying socket: {e}. Shutting down."
                    );
                    terminate.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }

        self.tracing
            .receive_batch_end
            .record(ProtocolTime::now_raw_nanos());

        self.local_channel_plr = self.channel_plr_model.get_plr();

        // 2. Check if we have to acknowledge decoded packets
        while let Ok((base_seqn, k)) = self.receiver_from_decoder.pop() {
            let block_ack_packet = BlockAckPacket::new(base_seqn, k);
            self.send_block_ack_queue.push_back(block_ack_packet);
        }

        // 3. Batch-send Feedback and BlockAck packets
        if let Err(e) = self.underlying_sock.send_feedback(
            &mut self.send_feedback_queue,
            &mut self.send_block_ack_queue,
            &mut self.tracing,
        ) {
            match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::Interrupted => {}
                _ => {
                    eprintln!("FATAL: Receiver encountered IO error: {e}. Shutting down.");
                    terminate.store(true, Ordering::Relaxed);
                }
            }
        }

        // 4. If any of the channels is abandoned, terminate the socket.
        if self.receiver_to_decoder.is_abandoned() || self.receiver_from_decoder.is_abandoned() {
            terminate.store(true, Ordering::Relaxed);
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<ReceiverTracing> {
        spawn_thread_with_timer("PRRT-receiver", PRRT_TICK_DURATION, move |timer| {
            // Main polling loop - controlled by Receiver
            loop {
                // Wait for next tick
                let _count = timer.read();

                // Execute task with tracing
                self.tracing
                    .task_start
                    .record(ProtocolTime::now_raw_nanos());

                self.task(&terminate);

                self.tracing.task_end.record(ProtocolTime::now_raw_nanos());

                if terminate.load(Ordering::Relaxed) {
                    // Thread is shutting down.
                    break;
                }
            }

            // Return tracing data
            self.tracing
        })
    }
}
