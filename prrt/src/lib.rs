use std::{
    collections::BTreeMap,
    io::Error,
    net::SocketAddr,
    sync::{
        mpsc::{self, channel, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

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

#[derive(Debug)]
struct Flow {
    target_plr: f64,
    target_delay: Duration,
    source_rate_model: ApplicationDatarateModel,
    packet_scheduler_tx: Sender<SendablePacket>,
    rx: Receiver<Vec<u8>>,
}

#[derive(Debug)]
pub struct Sock {
    underlying_sock: Arc<UnderlyingSock>,
    flows: Vec<Flow>,
    sender_thread: thread::JoinHandle<()>,
    sender_channel: mpsc::Sender<SendablePacket>,
    //receiver_thread: thread::JoinHandle<()>,
}

struct SendablePacket(Vec<u8>);

impl Sock {
    fn initialize_prrt(s: UnderlyingSock) -> Result<Self, Error> {
        let (packet_scheduler_tx, packet_scheduler_rx) = channel::<SendablePacket>();

        let s = Arc::new(s);
        let s_clone = s.clone();
        let packet_scheduler = thread::spawn(move || loop {
            match packet_scheduler_rx.recv() {
                Ok(packet) => {
                    match s_clone.send(packet.0.as_slice()) {
                        Ok(len) => println!("SENDER_THREAD: send {len} bytes"),
                        Err(e) => panic!("{e}"),
                    };
                }
                Err(e) => {
                    // All senders dropped -> stopping.
                    println!("SENDER_THREAD shutdown: {e}");
                    break;
                }
            }
        });

        Ok(Self {
            underlying_sock: s,
            flows: vec![],
            sender_thread: packet_scheduler,
            sender_channel: packet_scheduler_tx,
        })
    }

    /// Creates a new prrt socket bound to the local_addr and prepared to send to the remote_addr.
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s: UnderlyingSock = UnderlyingSock::new_sender(local_addr, remote_addr)?;

        println!("Hello prrt Sock");
        Self::initialize_prrt(s)
    }

    /// Creates a new prrt socket bound to the local_addr and prepared to send to the remote_addr.
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_receiver(local_addr, remote_addr)?;

        println!("Hello prrt Sock");
        Self::initialize_prrt(s)
    }

    /// Creates a new flow (virtual channel) with an acceptable plr and delay.
    /// You can then send packets through the flow, which are guaranteed to arrive within your constraints.
    /// If prrt fails to meet the constraints, the flow will return an Error type indicating the cause.
    pub fn create_flow(&mut self, plr: f64, delay: Duration) -> FlowHandle {
        let (flow_tx, flow_rx) = mpsc::channel::<Vec<u8>>();

        let packet_scheduler_tx_clone = self.sender_channel.clone();

        let flow_handle = thread::spawn(move || {
            let flow = Flow {
                target_plr: plr,
                target_delay: delay,
                source_rate_model: ApplicationDatarateModel::Bounded(SourceDataRateModel {
                    packets: BTreeMap::new(),
                    current_total_bitrate: 0.,
                    last_cleanup: Instant::now(),
                    duration: delay,
                }),
                packet_scheduler_tx: packet_scheduler_tx_clone,
                rx: flow_rx,
            };

            loop {
                // TODO: handle scheduling (use recv_timeout)
                match flow.rx.recv() {
                    Ok(data) => {
                        let _ = flow.packet_scheduler_tx.send(SendablePacket(data));
                    }
                    Err(_) => break,
                }
            }
        });

        let fh: FlowHandle = FlowHandle {
            thread_handle: flow_handle,
            tx: flow_tx,
        };

        fh
    }

    /// Creates a new lossless flow (virtual channel).
    /// The packets will be send with best effort and are guaranteed to arrive at the receiver.
    /// With a plr of 0, the delay becomes unbounded, meaning there are no timing guarantees.
    pub fn create_flow_lossless(&self) -> FlowHandle {
        let (flow_tx, flow_rx) = mpsc::channel::<Vec<u8>>();

        let packet_scheduler_tx_clone = self.sender_channel.clone();

        let flow_handle = thread::spawn(move || {
            let flow = Flow {
                target_plr: 0.,
                target_delay: Duration::MAX,
                source_rate_model: ApplicationDatarateModel::UnBounded(
                    LosslessSourceDataRateModel {},
                ),
                packet_scheduler_tx: packet_scheduler_tx_clone,
                rx: flow_rx,
            };

            loop {
                // TODO: handle scheduling (use recv_timeout)
                match flow.rx.recv() {
                    Ok(data) => {
                        let _ = flow.packet_scheduler_tx.send(SendablePacket(data));
                    }
                    Err(_) => break,
                }
            }
        });

        let fh: FlowHandle = FlowHandle {
            thread_handle: flow_handle,
            tx: flow_tx,
        };

        fh
    }

    /// Receive a packet.
    pub fn receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.underlying_sock.receive(buffer)
    }
}

pub struct FlowHandle {
    thread_handle: JoinHandle<()>,
    tx: Sender<Vec<u8>>,
}

impl FlowHandle {
    pub fn send(&self, message: &[u8]) -> Result<usize, Error> {
        match self.tx.send(message.to_vec()) {
            Ok(_) => Ok(message.len()),
            Err(e) => panic!("{e}"),
        }
    }

    pub fn close(self) {
        drop(self.tx);
        self.thread_handle.join().expect("Failed to join");
    }
}

/// ----------------------- SourceDataRateModel -----------------------

#[derive(Debug)]
enum ApplicationDatarateModel {
    Bounded(SourceDataRateModel),
    UnBounded(LosslessSourceDataRateModel),
}

trait DataRateModel {
    fn insert_packet(&mut self, length: u32, source_time: Instant);
    fn bitrate(&mut self) -> f64;
}

#[derive(Debug)]
struct LosslessSourceDataRateModel {}

impl DataRateModel for LosslessSourceDataRateModel {
    fn insert_packet(&mut self, _length: u32, _source_time: Instant) {}

    fn bitrate(&mut self) -> f64 {
        0.
    }
}
#[derive(Debug)]
struct SourceDataRateModelPacket {
    rate: f64,
    deadline: Instant,
}
#[derive(Debug)]
pub struct SourceDataRateModel {
    packets: BTreeMap<Instant, SourceDataRateModelPacket>,
    current_total_bitrate: f64,
    last_cleanup: Instant,
    duration: Duration,
}

impl DataRateModel for SourceDataRateModel {
    fn insert_packet(&mut self, length: u32, source_time: Instant) {
        let rate: f64 = length as f64 / self.duration.as_secs_f64();
        let deadline = source_time + self.duration;

        match self.packets.entry(deadline) {
            std::collections::btree_map::Entry::Vacant(vacant_entry) => {
                vacant_entry.insert(SourceDataRateModelPacket { rate, deadline });
            }
            std::collections::btree_map::Entry::Occupied(mut occupied_entry) => {
                // This is extremely unlikely.
                occupied_entry.get_mut().rate += rate;
            }
        }

        self.current_total_bitrate += rate;
    }

    fn bitrate(&mut self) -> f64 {
        let now = Instant::now();
        self.last_cleanup = now;

        // remove expired packets.
        // Maybe optimize by not iteratig but cutting out a subtree
        //  This opt. is good if |reads| << |writes| TODO: figure out if this is the case.
        while let Some(entry) = self.packets.first_entry() {
            if &now >= entry.key() {
                self.current_total_bitrate -= entry.remove().rate;
            } else {
                break;
            }
        }

        self.current_total_bitrate
    }
}
