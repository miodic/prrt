use std::collections::VecDeque;
use std::io::{Error, ErrorKind};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::constants::{MTU, PRRT_TICK_DURATION, RINGBUFFER_CAPACITY, SOCKET_BATCH_SIZE};
use crate::packet::packet_buffer::PacketBuffer;
use crate::packet::{BlockAckPacket, FeedbackPacket, ParityPacket, SourcePacket};
use crate::receiver::ReceiverTracing;
use crate::sender::SenderTracing;
use crate::threading::spawn_thread_with_timer;
use crate::types::{ProtocolTime, Timestamp};

use dtls::Sock as UnderlyingDtlsSock;
use rtrb::{Consumer, Producer, RingBuffer};

/// A thread-safe wrapper around the DTLS socket using 3 separate SPSC channels
/// to limit Mutex contention between Sender and Receiver.
///
/// TODO: optimize this and skip mutexes entirely, its only for safety currently.
/// TODO: we can do this by splitting this socket up into individual domains (i.e. SenderSock, ReceiverSock)
pub struct Sock {
    // Channel 1: Sender Thread -> DTLS Thread (Data Packets)
    sender_to_dtls: Mutex<Producer<Vec<u8>>>,
    // Channel 2: Receiver Thread -> DTLS Thread (Feedback/ACK Packets)
    receiver_to_dtls: Mutex<Producer<Vec<u8>>>,
    // Channel 3: DTLS Thread -> Receiver Thread (Incoming Packets)
    receiver_from_dtls: Mutex<Consumer<Vec<u8>>>,
}

/// This thread owns the dtls socket, and communictes with rtrb channels to sender/consumer.
pub struct DtlsThread {
    dtls_from_sender: Consumer<Vec<u8>>,
    dtls_from_receiver: Consumer<Vec<u8>>,
    dtls_to_receiver: Producer<Vec<u8>>,
    dtls_sock: UnderlyingDtlsSock,
    recv_buffer: [u8; MTU],
}

impl DtlsThread {
    fn new(
        dtls_from_sender: Consumer<Vec<u8>>,
        dtls_from_receiver: Consumer<Vec<u8>>,
        dtls_to_receiver: Producer<Vec<u8>>,
        dtls_sock: UnderlyingDtlsSock,
    ) -> Self {
        Self {
            dtls_from_sender,
            dtls_from_receiver,
            dtls_to_receiver,
            dtls_sock,
            recv_buffer: [0u8; MTU],
        }
    }

    fn task(&mut self) {
        // 1. Forward Feedback packets first, they contain timing information.
        while let Ok(packet) = self.dtls_from_receiver.pop() {
            let _ = self.dtls_sock.send(&packet);
        }

        // 2. Forward Data packets from the sende
        while let Ok(packet) = self.dtls_from_sender.pop() {
            let _ = self.dtls_sock.send(&packet);
        }

        // 3. Receive packets from dtls
        loop {
            match self.dtls_sock.receive(&mut self.recv_buffer) {
                Ok(n) => {
                    if n > 0 {
                        // Push to Incoming Channel
                        if let Err(_) = self.dtls_to_receiver.push(self.recv_buffer[..n].to_vec()) {
                            // If ring buffer is full, we must drop the packet.
                            // PRRT congestion control will handle the loss.
                            break;
                        }
                    }
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                    break; // Socket empty
                }
                Err(_) => {
                    break; // Error or disconnect
                }
            }
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("prrt-dtls", PRRT_TICK_DURATION, move |timer| {
            // Main polling loop of DtlsThread
            loop {
                // Wait for next tick
                let _count = timer.read();

                self.task();

                if terminate.load(Ordering::Relaxed) {
                    // Thread is shutting down.
                    break;
                }
            }
        })
    }
}

impl Sock {
    pub fn new(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
        is_sender: bool,
    ) -> Result<(Self, DtlsThread), Error> {
        // 1. Channels
        let (sender_to_dtls, dtls_from_sender) = RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);
        let (receiver_to_dtls, dtls_from_receiver) =
            RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);
        let (dtls_to_receiver, receiver_from_dtls) =
            RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);

        // 2. create internal DTLS socket
        let dtls_sock = if is_sender {
            UnderlyingDtlsSock::new_sender(local_addr, remote_addr)
                .expect("Failed to create DTLS sender")
        } else {
            UnderlyingDtlsSock::new_receiver(local_addr, remote_addr)
                .expect("Failed to create DTLS receiver")
        };

        // 3. Create the DtlsThread
        let runner = DtlsThread::new(
            dtls_from_sender,
            dtls_from_receiver,
            dtls_to_receiver,
            dtls_sock,
        );

        // 4. Create the Sock
        let sock = Sock {
            sender_to_dtls: Mutex::new(sender_to_dtls),
            receiver_to_dtls: Mutex::new(receiver_to_dtls),
            receiver_from_dtls: Mutex::new(receiver_from_dtls),
        };

        Ok((sock, runner))
    }

    pub fn new_receiver(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
    ) -> Result<(Self, DtlsThread), Error> {
        Self::new(local_addr, remote_addr, false)
    }

    pub fn new_sender(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
    ) -> Result<(Self, DtlsThread), Error> {
        Self::new(local_addr, remote_addr, true)
    }

    /// This is the function the sender uses to send data packets.
    ///
    /// This uses the `sender_to_dtls` channel.
    pub fn send_packets(
        &self,
        source_packets: &mut VecDeque<SourcePacket>,
        parity_packets: &mut VecDeque<ParityPacket>,
        tracing: &mut SenderTracing,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;
        let send_time = ProtocolTime::now_raw_nanos();

        // Lock only the data channel (uncontended by Receiver thread)
        let mut tx = self
            .sender_to_dtls
            .lock()
            .map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;

        // 1. Process Source Packets
        while let Some(mut packet) = source_packets.pop_front() {
            packet.set_t0(Timestamp::now()).unwrap();
            // Combine Header + Payload
            let header = packet.src_and_app_header();
            let payload = packet.payload.payload_slice();
            let mut buffer = Vec::with_capacity(header.len() + payload.len());
            buffer.extend_from_slice(&header);
            buffer.extend_from_slice(payload);

            if tx.push(buffer).is_ok() {
                total_sent += 1;
                tracing
                    .source_packet_send
                    .record((send_time, packet.seq().unwrap()));
            } else {
                source_packets.push_front(packet);
                break;
            }
        }

        // 2. Process Parity Packets
        while let Some(packet) = parity_packets.pop_front() {
            if tx.push(packet.bytes.to_vec()).is_ok() {
                total_sent += 1;
                tracing.parity_packet_send.record((
                    send_time,
                    packet.base_sequence_number().unwrap(),
                    packet.block_k().unwrap().into(),
                    packet.block_index().unwrap().into(),
                ));
            } else {
                parity_packets.push_front(packet);
                break;
            }
        }

        Ok(total_sent)
    }

    /// This is the function the receiver uses to send feedback.
    ///
    /// This uses the `receiver_to_dtls` channel
    pub fn send_feedback(
        &self,
        feedback_packets: &mut VecDeque<FeedbackPacket>,
        block_ack_packets: &mut VecDeque<BlockAckPacket>,
        tracing: &mut ReceiverTracing,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;
        let send_time = ProtocolTime::now_raw_nanos();

        let mut tx = self
            .receiver_to_dtls
            .lock()
            .map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;

        while let Some(mut packet) = feedback_packets.pop_front() {
            packet.set_t2(Timestamp::now()).unwrap();
            if tx.push(packet.bytes.to_vec()).is_ok() {
                total_sent += 1;
                tracing
                    .feedback_packet_send
                    .record((send_time, packet.ack_sequence_number().unwrap()));
            } else {
                feedback_packets.push_front(packet);
                break;
            }
        }

        while let Some(packet) = block_ack_packets.pop_front() {
            if tx.push(packet.bytes.to_vec()).is_ok() {
                total_sent += 1;
                tracing.block_ack_packet_send.record((
                    send_time,
                    packet.ack_sequence_number().unwrap(),
                    packet.k().unwrap().into(),
                ));
            } else {
                block_ack_packets.push_front(packet);
                break;
            }
        }

        Ok(total_sent)
    }

    /// This is the function the receiver uses to receive packets.
    ///
    /// This uses the `receiver_from_dtls` channel
    pub fn receive_batch(
        &self,
        buffers: &mut [PacketBuffer; SOCKET_BATCH_SIZE],
    ) -> Result<(usize, [usize; SOCKET_BATCH_SIZE]), Error> {
        let mut count = 0;
        let mut sizes = [0; SOCKET_BATCH_SIZE];

        if let Ok(mut rx) = self.receiver_from_dtls.lock() {
            for i in 0..SOCKET_BATCH_SIZE {
                if let Ok(packet) = rx.pop() {
                    let len = packet.len();
                    if len <= MTU {
                        buffers[i].bytes[..len].copy_from_slice(&packet);
                        sizes[i] = len;
                        count += 1;
                    }
                } else {
                    break;
                }
            }
        }
        if count == 0 {
            Err(ErrorKind::WouldBlock.into())
        } else {
            Ok((count, sizes))
        }
    }

    // Legacy/Generic Single Packet methods (required for broad compatibility)

    pub fn _send(&self, message: &[u8]) -> Result<usize, Error> {
        // Default to data channel for generic sends
        let mut tx = self
            .sender_to_dtls
            .lock()
            .map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;
        tx.push(message.to_vec())
            .map_err(|_| Error::new(ErrorKind::WouldBlock, "Channel full"))?;
        Ok(message.len())
    }

    pub fn _receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        let mut rx = self
            .receiver_from_dtls
            .lock()
            .map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;

        match rx.pop() {
            Ok(packet) => {
                let len = packet.len().min(buffer.len());
                buffer[..len].copy_from_slice(&packet[..len]);
                Ok(len)
            }
            Err(_) => Err(Error::new(ErrorKind::WouldBlock, "Channel empty")),
        }
    }
}
