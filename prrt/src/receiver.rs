use std::{
    sync::{atomic::AtomicBool, mpsc::Sender, Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Instant, SystemTime, UNIX_EPOCH},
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

use crate::{
    model::ChannelModel,
    packet::{DataPacket, Packet, MTU},
};

pub struct Receiver {
    underlying_sock: Arc<UnderlyingSock>,
    decoder_tx: Sender<DataPacket>,
    terminate: Arc<AtomicBool>,
    channel_model: Arc<Mutex<ChannelModel>>,
}

impl Receiver {
    pub fn new(
        underlying_sock: Arc<UnderlyingSock>,
        decoder_tx: Sender<DataPacket>,
        terminate: Arc<AtomicBool>,
        channel_model: Arc<Mutex<ChannelModel>>,
    ) -> Self {
        Self {
            underlying_sock,
            decoder_tx,
            terminate,
            channel_model,
        }
    }

    pub fn run(self) -> JoinHandle<()> {
        thread::Builder::new()
            .name(String::from("receiver"))
            .spawn(move || loop {
                let mut buff = vec![0; MTU];
                match self.underlying_sock.receive(&mut buff) {
                    Ok(bytes) => {
                        buff.truncate(bytes);
                    }
                    Err(e) => {
                        if self.terminate.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        } else {
                            continue;
                        }
                    },
                }
                match Packet::from(buff) {
                    Some(p) => match p {
                        Packet::SourcePacket(source_packet) => {
                            // Send ack
                            self.underlying_sock
                                .send(&source_packet.ack(self.channel_model.lock().unwrap().plr()))
                                .unwrap_or_else(|e| {
                                    eprintln!("ERROR RECEIVER: failed to send source packet acknowledgment to underlying_sock: {e}");
                                    0
                                });
                            // Send source packet to decoder
                            self.decoder_tx
                                .send(DataPacket::SourcePacket(source_packet))
                                .unwrap_or_else(|e| {
                                    eprintln!("ERROR RECEIVER: failed to send source packet via decoder_tx: {e}");
                                });
                        },
                        Packet::ParityPacket(parity_packet) => {
                            // Send ack
                            self.underlying_sock.send(&parity_packet.ack(self.channel_model.lock().unwrap().plr())).unwrap_or_else(|e| {
                                eprintln!("ERROR RECEIVER: failed to send parity packet acknowledgment to underlying_sock: {e}");
                                0
                            });
                            // Send parity packet to decoder
                            self
                                .decoder_tx
                                .send(DataPacket::ParityPacket(parity_packet)).unwrap_or_else(|e| {
                                    eprintln!("ERROR RECEIVER: failed to send parity packet via decoder_tx: {e}");
                                });
                        },
                        Packet::FeedbackPacket(feedback_packet) => {
                            let now: u32 = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap()
                                .as_micros() as u32;
                            self.channel_model.lock().unwrap().update_from_feedback(feedback_packet, now);
                            
                            
                        }
                    },
                    None => {
                        println!("WARN: Received malformed packet, ignoring");
                    }
                };
            })
            .unwrap()
    }
}
