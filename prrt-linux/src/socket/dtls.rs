use std::io::{Error, ErrorKind};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::constants::{MTU, PRRT_TICK_DURATION, RINGBUFFER_CAPACITY, SOCKET_BATCH_SIZE};
use prrt_core::types::cache::packet_buffer::PacketBuffer;
use crate::threading::spawn_thread_with_timer;

use dtls::Sock as UnderlyingDtlsSock;
use rtrb::{Consumer, Producer, RingBuffer};

pub struct Sock {
    sender_to_dtls: Mutex<Producer<Vec<u8>>>,
    receiver_to_dtls: Mutex<Producer<Vec<u8>>>,
    receiver_from_dtls: Mutex<Consumer<Vec<u8>>>,
}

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
        while let Ok(packet) = self.dtls_from_receiver.pop() {
            let _ = self.dtls_sock.send(&packet);
        }

        while let Ok(packet) = self.dtls_from_sender.pop() {
            let _ = self.dtls_sock.send(&packet);
        }

        loop {
            match self.dtls_sock.receive(&mut self.recv_buffer) {
                Ok(n) => {
                    if n > 0 {
                        if self.dtls_to_receiver.push(self.recv_buffer[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("prrt-dtls", PRRT_TICK_DURATION, move |timer| {
            loop {
                let _count = timer.read();
                self.task();
                if terminate.load(Ordering::Relaxed) { break; }
            }
        })
    }
}

impl Sock {
    pub fn new(local_addr: SocketAddr, remote_addr: SocketAddr, is_sender: bool) -> Result<(Self, DtlsThread), Error> {
        let (sender_to_dtls, dtls_from_sender) = RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);
        let (receiver_to_dtls, dtls_from_receiver) = RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);
        let (dtls_to_receiver, receiver_from_dtls) = RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);

        let dtls_sock = if is_sender {
            UnderlyingDtlsSock::new_sender(local_addr, remote_addr)
                .expect("Failed to create DTLS sender")
        } else {
            UnderlyingDtlsSock::new_receiver(local_addr, remote_addr)
                .expect("Failed to create DTLS receiver")
        };

        let runner = DtlsThread::new(dtls_from_sender, dtls_from_receiver, dtls_to_receiver, dtls_sock);

        let sock = Sock {
            sender_to_dtls: Mutex::new(sender_to_dtls),
            receiver_to_dtls: Mutex::new(receiver_to_dtls),
            receiver_from_dtls: Mutex::new(receiver_from_dtls),
        };

        Ok((sock, runner))
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<(Self, DtlsThread), Error> {
        Self::new(local_addr, remote_addr, false)
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<(Self, DtlsThread), Error> {
        Self::new(local_addr, remote_addr, true)
    }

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

    pub fn _send(&self, message: &[u8]) -> Result<usize, Error> {
        let mut tx = self.sender_to_dtls.lock().map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;
        tx.push(message.to_vec()).map_err(|_| Error::new(ErrorKind::WouldBlock, "Channel full"))?;
        Ok(message.len())
    }

    pub fn _receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        let mut rx = self.receiver_from_dtls.lock().map_err(|_| Error::new(ErrorKind::Other, "Mutex poisoned"))?;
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