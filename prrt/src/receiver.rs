use crate::{
    ChannelLossModelReceiver, ChannelLossModelSender,
    constants::{MTU, PRRT_TICK_DURATION, SOCKET_BATCH_SIZE},
    model::{ChannelDelayModel, channel_loss_average_receiver::PaketLossRate},
    packet::{
        BlockAckPacket, DataPacket, FeedbackPacket, PacketType, ParityPacket, SourcePacket,
        packet_buffer::PacketBuffer,
    },
    threading::spawn_polling_thread,
    types::{
        AtomicSequenceNumberStore, ProtocolTime, SequenceNumber, Timestamp, socket::UnderlyingSock,
    },
};

use std::{
    collections::VecDeque,
    io::ErrorKind,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};

pub struct Receiver {
    underlying_sock: Arc<UnderlyingSock>,
    receiver_to_decoder: Producer<DataPacket>,
    receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
    terminate: Arc<AtomicBool>,
    sender_loss_model: Arc<Mutex<ChannelLossModelSender>>,
    sender_delay_model: Arc<ChannelDelayModel>,
    receiver_loss_model: Arc<Mutex<ChannelLossModelReceiver>>,
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    receive_buffers: VecDeque<PacketBuffer>,
    send_feedback_queue: VecDeque<FeedbackPacket>,
    send_block_ack_queue: VecDeque<BlockAckPacket>,
}

impl Receiver {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        underlying_sock: Arc<UnderlyingSock>,
        receiver_to_decoder: Producer<DataPacket>,
        receiver_from_decoder: Consumer<(SequenceNumber, u8)>,
        terminate: Arc<AtomicBool>,
        sender_loss_model: Arc<Mutex<ChannelLossModelSender>>,
        sender_delay_model: Arc<ChannelDelayModel>,
        receiver_loss_model: Arc<Mutex<ChannelLossModelReceiver>>,
        sender_seqn_store: Arc<AtomicSequenceNumberStore>,
    ) -> Self {
        Self {
            underlying_sock,
            receiver_to_decoder,
            receiver_from_decoder,
            terminate,
            sender_loss_model,
            sender_delay_model,
            receiver_loss_model,
            sender_seqn_store,
            receive_buffers: VecDeque::with_capacity(SOCKET_BATCH_SIZE),
            send_feedback_queue: VecDeque::new(),
            send_block_ack_queue: VecDeque::new(),
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-receiver", PRRT_TICK_DURATION, move || {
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
                                        // Generate ack from the source packet and enqueue it for batch-sending. TODO: investigate if batching is acceptable.
                                        let plr = self.receiver_loss_model.lock().unwrap().plr();
                                        self.send_feedback_queue.push_back(source_packet.ack(plr));

                                        // Send source packet to decoder
                                        self.receiver_to_decoder
                                                .push(DataPacket::SourcePacket(source_packet))
                                                .unwrap_or_else(|e| {
                                                    eprintln!("ERROR RECEIVER: failed to send source packet via receiver_to_decoder: Buffer is full, dropping packet{e} open:{}", self.receiver_to_decoder.slots());
                                                });
                                    };
                                }
                                PacketType::Parity => {
                                    // construct ParityPacket by consuming buffer
                                    let mut bytes: Vec<u8> = (buffer.bytes as Box<[u8]>).into_vec();
                                    bytes.truncate(len);
                                    if let Ok(parity_packet) = ParityPacket::from_bytes(bytes) {
                                        // Send parity packet to decoder
                                        self.receiver_to_decoder
                                            .push(DataPacket::ParityPacket(parity_packet)).unwrap_or_else(|e| {
                                                panic!("ERROR RECEIVER: failed to send parity packet via receiver_to_decoder: Buffer is full, dropping packet: {e}");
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

                                        let plr: PaketLossRate = feedback_packet.plr().unwrap();
                                        let seqn: SequenceNumber =
                                            feedback_packet.ack_sequence_number().unwrap();

                                        ProtocolTime::update(clock_offset_micros, 0, t3.micros());
                                        self.sender_seqn_store.set(seqn.into());
                                        self.sender_loss_model.lock().unwrap().update(plr);
                                        self.sender_delay_model.update(rtt_micros);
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
                                        self.sender_seqn_store
                                            .set_range(seqn.into(), usize::from(seqn) + k as usize); // TODO: i think this can break when wrapping (maybe fix with window-advance cleanup).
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
                        self.terminate.store(true, Ordering::Relaxed);
                        return false;
                    }
                }
            }

            // 2. check if we have to acknowledge decoded packets:
            while let Ok((base_seqn, k)) = self.receiver_from_decoder.pop() {
                let block_ack_packet = BlockAckPacket::new(base_seqn, k);
                self.send_block_ack_queue.push_back(block_ack_packet);
            }

            // 3. batch-send Feedback and BlockAck packets
            if let Err(e) = self.underlying_sock.send_feedback(
                &mut self.send_feedback_queue,
                &mut self.send_block_ack_queue,
            ) {
                match e.kind() {
                    ErrorKind::WouldBlock | ErrorKind::Interrupted => {}
                    _ => {
                        eprintln!("FATAL: Receiver encountered IO error: {e}. Shutting down.");
                        self.terminate.store(true, Ordering::Relaxed);
                        return false;
                    }
                }
            }

            !self.terminate.load(Ordering::Relaxed)
        })
    }
}
