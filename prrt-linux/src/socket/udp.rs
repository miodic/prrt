use std::io::Error;
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::io::AsRawFd;
use std::sync::Arc;
use std::mem::MaybeUninit;

use libc::{c_uint, c_void, iovec, mmsghdr, msghdr};

use prrt_core::{
    packet::{
        blockack::BlockAckPacket, feedback::FeedbackPacket, parity::ParityPacket,
        source::SourcePacket,
    },
    types::cache::TxDatagram,
};

use crate::{constants::SOCKET_BATCH_SIZE, protocol_time::ProtocolTime};

pub struct Sock {
    s: UdpSocket,
}

impl Sock {
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;
        s.set_nonblocking(true)?;
        Ok(Sock { s })
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;
        s.set_nonblocking(true)?;
        Ok(Sock { s })
    }

    /// Directly read incoming datagrams into pre-allocated pool buffers
    pub fn receive_batch(
        &self,
        buffers: &mut [Option<TxDatagram>],
    ) -> Result<usize, Error> {
        let mut iovecs_buf: [MaybeUninit<iovec>; SOCKET_BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
        let mut msghdrs_buf: [MaybeUninit<msghdr>; SOCKET_BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
        let mut mmsgs_buf: [MaybeUninit<mmsghdr>; SOCKET_BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];

        let mut msg_idx = 0;

        unsafe {
            for i in 0..buffers.len() {
                if let Some(buf) = &mut buffers[i] {
                    iovecs_buf[msg_idx].write(iovec {
                        iov_base: buf.as_mut_ptr() as *mut c_void,
                        iov_len: buf.len(), // Length was set to MTU by the caller
                    });

                    msghdrs_buf[msg_idx].write({
                        let mut hdr: msghdr = std::mem::zeroed();
                        hdr.msg_iov = iovecs_buf[msg_idx].as_mut_ptr();
                        hdr.msg_iovlen = 1;
                        hdr
                    });

                    mmsgs_buf[msg_idx].write({
                        let mut mmsg: mmsghdr = std::mem::zeroed();
                        mmsg.msg_hdr = *msghdrs_buf[msg_idx].as_ptr();
                        mmsg
                    });

                    msg_idx += 1;
                } else {
                    break;
                }
            }

            if msg_idx == 0 {
                return Ok(0);
            }

            let result = libc::recvmmsg(
                self.s.as_raw_fd(),
                mmsgs_buf.as_mut_ptr() as *mut mmsghdr,
                msg_idx as c_uint,
                libc::MSG_DONTWAIT,
                std::ptr::null_mut(),
            );

            if result < 0 {
                return Err(Error::last_os_error());
            }

            let num_received = result as usize;

            // Trim the datagram slices to the actual bytes received
            for i in 0..num_received {
                let msg = mmsgs_buf[i].assume_init_ref();
                if let Some(buf) = &mut buffers[i] {
                    buf.set_len(msg.msg_len as usize);
                }
            }

            Ok(num_received)
        }
    }

    /// Send Source and Parity packets with recvmmsg using flattened arrays.
    pub fn send_packets(
        &self,
        source_packets: &mut Vec<Arc<SourcePacket>>,
        parity_packets: &mut Vec<ParityPacket>,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;

        while !source_packets.is_empty() || !parity_packets.is_empty() {
            let mut iovecs_buf: [MaybeUninit<iovec>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
            let mut msghdrs_buf: [MaybeUninit<msghdr>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
            let mut mmsgs_buf: [MaybeUninit<mmsghdr>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];

            let source_count = source_packets.len().min(SOCKET_BATCH_SIZE);
            let remaining = SOCKET_BATCH_SIZE - source_count;
            let parity_count = parity_packets.len().min(remaining);
            let batch_total = source_count + parity_count;

            if batch_total == 0 {
                break;
            }

            let now = ProtocolTime::now();
            // SAFETY: the encoder never reads the t0 header, it only operates on deadline + application data.
            for packet in source_packets.iter().take(source_count) {
                unsafe {
                    let ptr = Arc::as_ptr(packet) as *mut SourcePacket;
                    (*ptr).set_t0(now).unwrap();
                }
            }

            unsafe {
                for i in 0..batch_total {
                    let slice = if i < source_count {
                        &source_packets[i].datagram[..]
                    } else {
                        &parity_packets[i - source_count].datagram[..]
                    };

                    iovecs_buf[i].write(iovec {
                        iov_base: slice.as_ptr() as *mut c_void,
                        iov_len: slice.len(),
                    });

                    msghdrs_buf[i].write({
                        let mut hdr: msghdr = std::mem::zeroed();
                        hdr.msg_iov = iovecs_buf[i].as_mut_ptr();
                        hdr.msg_iovlen = 1;
                        hdr
                    });

                    mmsgs_buf[i].write({
                        let mut mmsg: mmsghdr = std::mem::zeroed();
                        mmsg.msg_hdr = *msghdrs_buf[i].as_ptr();
                        mmsg
                    });
                }

                let result = libc::sendmmsg(
                    self.s.as_raw_fd(),
                    mmsgs_buf.as_mut_ptr() as *mut mmsghdr,
                    batch_total as c_uint,
                    0,
                );

                if result < 0 {
                    return Err(Error::last_os_error());
                }

                let packets_sent = result as usize;
                total_sent += packets_sent;

                let source_sent = source_count.min(packets_sent);
                let parity_sent = packets_sent.saturating_sub(source_count);

                source_packets.drain(0..source_sent);
                parity_packets.drain(0..parity_sent);

                if packets_sent < batch_total {
                    break; // Backpressure: socket buffer full, continue next tick
                }
            }
        }
        Ok(total_sent)
    }

    /// Optimized sending for Control/Feedback packets
    pub fn send_feedback(
        &self,
        feedback_packets: &mut Vec<FeedbackPacket>,
        block_ack_packets: &mut Vec<BlockAckPacket>,
    ) -> Result<usize, Error> {
        let mut total_sent = 0;

        while !feedback_packets.is_empty() || !block_ack_packets.is_empty() {
            let mut iovecs_buf: [MaybeUninit<iovec>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
            let mut msghdrs_buf: [MaybeUninit<msghdr>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];
            let mut mmsgs_buf: [MaybeUninit<mmsghdr>; SOCKET_BATCH_SIZE] =
                [const { MaybeUninit::uninit() }; SOCKET_BATCH_SIZE];

            let feedback_count = feedback_packets.len().min(SOCKET_BATCH_SIZE);
            let remaining = SOCKET_BATCH_SIZE - feedback_count;
            let block_ack_count = block_ack_packets.len().min(remaining);
            let batch_total = feedback_count + block_ack_count;

            if batch_total == 0 {
                break;
            }

            for packet in feedback_packets.iter_mut().take(feedback_count) {
                packet.set_t2(ProtocolTime::now()).unwrap();
            }

            unsafe {
                for i in 0..batch_total {
                    let slice = if i < feedback_count {
                        &feedback_packets[i].bytes[..]
                    } else {
                        &block_ack_packets[i - feedback_count].bytes[..]
                    };

                    iovecs_buf[i].write(iovec {
                        iov_base: slice.as_ptr() as *mut c_void,
                        iov_len: slice.len(),
                    });

                    msghdrs_buf[i].write({
                        let mut hdr: msghdr = std::mem::zeroed();
                        hdr.msg_iov = iovecs_buf[i].as_mut_ptr();
                        hdr.msg_iovlen = 1;
                        hdr
                    });

                    mmsgs_buf[i].write({
                        let mut mmsg: mmsghdr = std::mem::zeroed();
                        mmsg.msg_hdr = *msghdrs_buf[i].as_ptr();
                        mmsg
                    });
                }

                let result = libc::sendmmsg(
                    self.s.as_raw_fd(),
                    mmsgs_buf.as_mut_ptr() as *mut mmsghdr,
                    batch_total as c_uint,
                    0,
                );

                if result < 0 {
                    return Err(Error::last_os_error());
                }

                let packets_sent = result as usize;
                total_sent += packets_sent;

                let feedback_sent = feedback_count.min(packets_sent);
                let block_ack_sent = packets_sent.saturating_sub(feedback_count);

                feedback_packets.drain(0..feedback_sent);
                block_ack_packets.drain(0..block_ack_sent);

                if packets_sent < batch_total {
                    break;
                }
            }
        }
        Ok(total_sent)
    }
}