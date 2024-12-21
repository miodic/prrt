use std::{
    sync::{mpsc, Arc},
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::packet::DataPacket;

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

struct Pace {
    interval: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            interval: Duration::from_micros(1), // TODO: what should this actually be?
        }
    }
}

pub struct Sender {
    pub sender_rx: mpsc::Receiver<DataPacket>,
    pace: Pace,
    pub underlying_sock: Arc<UnderlyingSock>,
}

impl Sender {
    pub fn new(
        sender_rx: mpsc::Receiver<DataPacket>,
        underlying_sock: Arc<UnderlyingSock>,
    ) -> Self {
        Self {
            sender_rx,
            pace: Pace::default(),
            underlying_sock,
        }
    }

    pub fn run(self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("sender"))
            .spawn(move || loop {
                //thread::sleep(self.pace.interval); // TODO: This is not accurate, use batched compensation?

                match self.sender_rx.recv() {
                    Ok(mut packet) => {
                        packet.timestamp_now();
                        self.underlying_sock
                            .send(packet.as_ref())
                            .unwrap_or_else(|e| {
                                eprintln!(
                                    "ERROR SENDER: failed to send packet to underlying socket: {e}"
                                );
                                0
                            })
                    }
                    Err(_) => break,
                };
            })
            .unwrap()
    }
}
