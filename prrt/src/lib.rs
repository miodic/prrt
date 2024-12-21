use std::{
    io::Error,
    net::SocketAddr,
    sync::{
        atomic::AtomicBool,
        mpsc::{self, channel},
        Arc, Mutex,
    },
    thread::{self},
    time::Duration,
};
mod constants;
mod decoder;
mod encoder;
mod model;
mod packet;
mod receiver;
mod scheduler;
mod sender;

use gf_block_coder::encoder::BlockEncoder;
use model::ChannelModel;
use packet::{DataPacket, Packet, SchedulerMessage};
use scheduler::Schedule;

#[cfg(all(
    not(feature = "dtls"),
    not(feature = "quic"),
    not(feature = "webtransport")
))]
use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
use dtls::Sock as UnderlyingSock;

#[cfg(feature = "quic")]
use quic::Sock as UnderlyingSock;

#[cfg(feature = "webtransport")]
use webtransport::Sock as UnderlyingSock;

/* #[derive(Debug)]
struct Flow {
    target_plr: f64,
    target_delay: Duration,
    source_rate_model: ApplicationDatarateModel,
    packet_scheduler_tx: Sender<SendablePacket>,
    rx: Receiver<Vec<u8>>,
} */

#[derive(Debug)]
pub struct Sock {
    underlying_sock: Arc<UnderlyingSock>,
    sender_thread: thread::JoinHandle<()>,
    receiver_thread: thread::JoinHandle<()>,
    scheduler_thread: thread::JoinHandle<()>,
    encoder_thread: thread::JoinHandle<()>,
    decoder_thread: thread::JoinHandle<()>,
    scheduler_tx: mpsc::Sender<SchedulerMessage>,
    socket_rx: mpsc::Receiver<Vec<u8>>,
    terminate: Arc<AtomicBool>,
}

impl Sock {
    fn initialize_prrt(s: UnderlyingSock) -> Result<Self, Error> {
        let underlying_sock = Arc::new(s);
        let channel_model: Arc<Mutex<ChannelModel>> = Arc::new(Mutex::new(ChannelModel::default()));

        let terminate: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        let (sender_tx, sender_rx) = channel::<DataPacket>();
        let (scheduler_tx, scheduler_rx) = channel::<SchedulerMessage>();
        let (encoder_tx, encoder_rx) = channel::<(BlockEncoder, Schedule)>();
        let (decoder_tx, decoder_rx) = channel::<DataPacket>();
        let (socket_tx, socket_rx) = channel::<Vec<u8>>();

        // Start all threads
        let receiver = receiver::Receiver::new(
            underlying_sock.clone(),
            decoder_tx,
            terminate.clone(),
            channel_model,
        );
        let receiver_thread = receiver.run();
        let decoder = decoder::Decoder::new(decoder_rx, socket_tx);
        let decoder_thread = decoder.run();
        let encoder = encoder::Encoder::new(encoder_rx, sender_tx.clone());
        let encoder_thread = encoder.run();
        let sender = sender::Sender::new(sender_rx, underlying_sock.clone());
        let sender_thread = sender.run();
        let scheduler = scheduler::Scheduler::new(encoder_tx, scheduler_rx, sender_tx);
        let scheduler_thread = scheduler.run();

        Ok(Self {
            underlying_sock,
            sender_thread,
            receiver_thread,
            scheduler_thread,
            encoder_thread,
            decoder_thread,
            scheduler_tx,
            socket_rx,
            terminate,
        })
    }

    /// Creates a new prrt socket bound to the local_addr and prepared to send to the remote_addr.
    pub fn new_sender(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
        plr: f64,
        delay: Duration,
    ) -> Result<Self, Error> {
        let s: UnderlyingSock = UnderlyingSock::new_sender(local_addr, remote_addr)?;

        println!("Hello prrt Sock");
        match Self::initialize_prrt(s) {
            Ok(s) => {
                s.update_constraints(plr, delay);
                Ok(s)
            }
            Err(e) => Err(e),
        }
    }

    /// Creates a new prrt socket bound to the local_addr and prepared to send to the remote_addr.
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_receiver(local_addr, remote_addr)?;

        println!("Hello prrt Sock");
        Self::initialize_prrt(s)
    }

    pub fn update_constraints(&self, plr: f64, delay: Duration) {
        self.scheduler_tx
            .send(SchedulerMessage::Configuration((plr, delay)))
            .unwrap_or_else(|e| {
                eprintln!("ERROR SOCKET: Failed to send new configuration via scheduler_tx: {e}");
            });
    }

    /// Receive a packet.
    pub fn receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        let res = self.socket_rx.recv().unwrap();
        buffer[..res.len()].copy_from_slice(&res);
        Ok(res.len())
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<(), Error> {
        match self
            .scheduler_tx
            .send(SchedulerMessage::Buffer(bytes.to_vec()))
        {
            Ok(_) => Ok(()),
            Err(e) => Err(Error::new(std::io::ErrorKind::BrokenPipe, e)),
        }
    }

    pub fn close(self) {
        // Signal the receiver thread to shut down.
        self.terminate
            .store(true, std::sync::atomic::Ordering::Relaxed);

        // Drop scheduler tx, this should cause the scheduler thread to join.
        drop(self.scheduler_tx);
        self.scheduler_thread.join().unwrap();
        // If the scheduler thread joned, the decoder will join.
        self.encoder_thread.join().unwrap();
        // If the scheduler and encoder thread joned, the sender will join.
        self.sender_thread.join().unwrap();
        // Now we Wait for the receiver thread to shut down.
        self.receiver_thread.join().unwrap();
        // If the receiver thread joined, the decoder thread will join.
        self.decoder_thread.join().unwrap();
        // Now it is safe to drop the underlying socket.
        drop(self.underlying_sock);
        // Done
        println!("socket closed successfuly");
    }
}
