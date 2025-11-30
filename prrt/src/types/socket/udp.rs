use std::collections::VecDeque;
use std::io::Error;
use std::net::SocketAddr;

use crate::{
    constants::{MTU, SOCKET_BATCH_SIZE},
    packet::{
        BlockAckPacket, FeedbackPacket, ParityPacket, SourcePacket, application::ApplicationPacket,
        packet_buffer::PacketBuffer,
    },
    receiver::ReceiverTracing,
    sender::SenderTracing,
    types::{ProtocolTime, Timestamp},
};
use udp::Sock as underlyingUdpSocket;

// Safe wrapper around underlying UDP socket
pub struct Sock {
    raw_socket: underlyingUdpSocket,
}

impl Sock {
    fn new(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        Ok(Sock {
            raw_socket: underlyingUdpSocket::new_sender(local_addr, remote_addr)?,
        })
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        Ok(Sock {
            raw_socket: underlyingUdpSocket::new_receiver(local_addr, remote_addr)?,
        })
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        Ok(Sock {
            raw_socket: underlyingUdpSocket::new_sender(local_addr, remote_addr)?,
        })
    }

    pub fn receive_batch(
        &self,
        buffers: &mut [PacketBuffer; SOCKET_BATCH_SIZE],
    ) -> Result<(usize, [usize; SOCKET_BATCH_SIZE]), Error> {
        // Receive a batch from the underlying socket into buffers.
        self.raw_socket
            .receive_batched::<PacketBuffer, MTU, SOCKET_BATCH_SIZE>(buffers)
    }

    /// send_packets
    ///
    /// Send source and parity packets with tracing
    ///
    /// TODO: we could use GSO to optimize sending packets of the same length (i.e. parity packets of a block).
    pub fn send_packets(
        &self,
        source_packets: &mut VecDeque<SourcePacket>,
        parity_packets: &mut VecDeque<ParityPacket>,
        tracing: &mut SenderTracing,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;

        // Send packets in batches of BATCH_SIZE until we dont have any left in store
        while !source_packets.is_empty() || !parity_packets.is_empty() {
            // We use stack-allocated arrays to avoid dynamic allocations
            let mut source_header_buffer = [[0u8; SourcePacket::PACKET_HEADER_BYTES
                + ApplicationPacket::PACKET_HEADER_BYTES];
                SOCKET_BATCH_SIZE];
            let mut source_payload_buffer: [&[u8]; SOCKET_BATCH_SIZE] = [&[]; SOCKET_BATCH_SIZE];

            // These are what the underlying socket wants.
            let mut source_messages: [(&[u8], &[u8]); SOCKET_BATCH_SIZE] =
                [(&[], &[]); SOCKET_BATCH_SIZE];
            let mut parity_messages: [&[u8]; SOCKET_BATCH_SIZE] = [&[]; SOCKET_BATCH_SIZE];

            // 1.0. compute batch split between source and parity.
            let source_count = source_packets.len().min(SOCKET_BATCH_SIZE);
            let remaining = SOCKET_BATCH_SIZE - source_count;
            let parity_count = parity_packets.len().min(remaining);

            if source_count == 0 && parity_count == 0 {
                // Nothing to send, we are done.
                break;
            }

            // 1.1. collect headers and payloads of SourcePackets into header_buffer and payload_buffer
            for (i, packet) in source_packets.iter_mut().take(source_count).enumerate() {
                // Make sure to timestamp outgoing source packets.
                packet.set_t0(Timestamp::now()).unwrap();
                source_header_buffer[i] = packet.src_and_app_header();
                source_payload_buffer[i] = packet.payload.payload_slice();
            }

            // 1.2. collect header_buffer and payload_buffer into source_messages
            for i in 0..source_count {
                source_messages[i] = (&source_header_buffer[i], source_payload_buffer[i]);
            }

            // 1.3. collect parity_messages from ParityPackets
            for (i, packet) in parity_packets.iter().take(parity_count).enumerate() {
                parity_messages[i] = &packet.bytes;
            }

            // 1.4. slice the fixed-size arrays into the valid messages
            let source_slice = &source_messages[..source_count];
            let parity_slice = &parity_messages[..parity_count];

            // 2. Send the prepared batch
            // This sends source packets first, then parity packets.
            let (source_sent, parity_sent) = self
                .raw_socket
                .send_batched::<SOCKET_BATCH_SIZE, { SOCKET_BATCH_SIZE * 2 }>(
                    source_slice,
                    parity_slice,
                )?;

            // 3. Track what we did send and record timestamps
            let send_time = ProtocolTime::now_raw_nanos();
            let packets_sent = source_sent + parity_sent;
            total_sent += packets_sent;

            // Record timestamps for sent source packets
            for packet in source_packets.iter().take(source_sent) {
                tracing
                    .source_packet_send
                    .record((send_time, packet.seq().unwrap()));
            }

            // Record timestamps for sent parity packets
            for packet in parity_packets.iter().take(parity_sent) {
                tracing.parity_packet_send.record((
                    send_time,
                    packet.base_sequence_number().unwrap(),
                    packet.block_k().unwrap().into(),
                    packet.block_index().unwrap().into(),
                ));
            }

            // Now drain the sent packets
            source_packets.drain(0..source_sent);
            parity_packets.drain(0..parity_sent);

            // 4. If we did not send the expected amount, the socket is likely overwhelmed, retry later.
            if packets_sent < (source_count + parity_count) {
                break;
            }
        }

        Ok(total_sent)
    }

    pub fn send_feedback(
        &self,
        feedback_packets: &mut VecDeque<FeedbackPacket>,
        block_ack_packets: &mut VecDeque<BlockAckPacket>,
        tracing: &mut ReceiverTracing,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;

        // Send packets in batches of BATCH_SIZE until we don't have any left in store
        while !feedback_packets.is_empty() || !block_ack_packets.is_empty() {
            // Stack-allocated array for combined messages
            let mut combined_messages: [&[u8]; SOCKET_BATCH_SIZE] = [&[]; SOCKET_BATCH_SIZE];

            // 1.0. Compute batch split between feedback and block_ack
            let feedback_count = feedback_packets.len().min(SOCKET_BATCH_SIZE);
            let remaining = SOCKET_BATCH_SIZE - feedback_count;
            let block_ack_count = block_ack_packets.len().min(remaining);

            if feedback_count == 0 && block_ack_count == 0 {
                // Nothing to send, we are done
                break;
            }

            // 1.1. collect FeedbackPackets into combined_messages
            for (i, packet) in feedback_packets.iter_mut().take(feedback_count).enumerate() {
                packet.set_t2(Timestamp::now()).unwrap();
                combined_messages[i] = &packet.bytes;
            }

            // 1.2. collect BlockAckPackets into combined_messages
            for (i, packet) in block_ack_packets.iter().take(block_ack_count).enumerate() {
                combined_messages[feedback_count + i] = &packet.bytes;
            }

            let combined_slice = &combined_messages[..feedback_count + block_ack_count];

            // 2. Send the prepared batch (empty source_slice, all packets as parity-style)
            let (_, packets_sent) = self
                .raw_socket
                .send_batched::<SOCKET_BATCH_SIZE, { SOCKET_BATCH_SIZE * 2 }>(
                    &[],
                    combined_slice,
                )?;

            // 3. Track what we sent and record timestamps
            let send_time = ProtocolTime::now_raw_nanos();
            total_sent += packets_sent;

            // Determine how many of each type were sent
            let feedback_sent = feedback_count.min(packets_sent);
            let block_ack_sent = packets_sent.saturating_sub(feedback_count);

            // Record timestamps for sent feedback packets
            for packet in feedback_packets.iter().take(feedback_sent) {
                tracing
                    .feedback_packet_send
                    .record((send_time, packet.ack_sequence_number().unwrap()));
            }

            // Record timestamps for sent block acknowledgment packets
            for packet in block_ack_packets.iter().take(block_ack_sent) {
                tracing.block_ack_packet_send.record((
                    send_time,
                    packet.ack_sequence_number().unwrap(),
                    packet.k().unwrap().into(),
                ));
            }

            // Now drain the sent packets
            feedback_packets.drain(0..feedback_sent);
            block_ack_packets.drain(0..block_ack_sent);

            // 4. If we didn't send the expected amount, socket is likely overwhelmed, retry later
            if packets_sent < (feedback_count + block_ack_count) {
                break;
            }
        }

        Ok(total_sent)
    }

    pub fn send(&self, message: &[u8]) -> Result<usize, Error> {
        self.raw_socket.send(message)
    }

    pub fn receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.raw_socket.receive(buffer)
    }
}
