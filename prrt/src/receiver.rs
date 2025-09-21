use crate::{
    ChannelLossModelReceiver, ChannelLossModelSender,
    constants::{DECODER_POLLING_INTERVAL, MTU},
    model::ChannelDelayModel,
    packet::{DataPacket, Packet, SimpleAckPacket},
    threading::spawn_polling_thread,
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp},
};

use std::{
    io::ErrorKind,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use rtrb::{Consumer, Producer};
#[cfg(not(feature = "dtls"))]
use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
use dtls::Sock as UnderlyingSock;

pub struct Receiver {
    underlying_sock: Arc<UnderlyingSock>,
    receiver_to_decoder: Producer<DataPacket>,
    receiver_from_decoder: Consumer<SequenceNumber>,
    terminate: Arc<AtomicBool>,
    sender_loss_model: Arc<Mutex<ChannelLossModelSender>>,
    sender_delay_model: Arc<ChannelDelayModel>,
    receiver_loss_model: Arc<Mutex<ChannelLossModelReceiver>>,
    sender_seqn_store: Arc<AtomicSequenceNumberStore>,
}

impl Receiver {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        underlying_sock: Arc<UnderlyingSock>,
        receiver_to_decoder: Producer<DataPacket>,
        receiver_from_decoder: Consumer<SequenceNumber>,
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
        }
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-receiver", DECODER_POLLING_INTERVAL, move || {
            loop {
                let mut buf = vec![0; MTU];

                match self.underlying_sock.receive(&mut buf) {
                    Ok(bytes) => {
                        buf.truncate(bytes);
                    }
                    Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                        // Nothing to receive, break out of the receiving loop.
                        break;
                    }
                    Err(e) => {
                        eprintln!(
                            "FATAL: Receiver encountered IO error on underlying socket: {e}. Shutting down."
                        );
                        self.terminate.store(false, Ordering::Relaxed);
                        return false;
                    }
                }
                match Packet::from(buf) {
                    Ok(p) => match p {
                        Packet::SourcePacket(source_packet) => {
                            // Send ack
                            let plr = self.receiver_loss_model.lock().unwrap().plr();
                            self.underlying_sock
                                .send(&source_packet.ack(plr).bytes)
                                .unwrap_or_else(|e| {
                                    eprintln!("ERROR RECEIVER: failed to send source packet acknowledgment to underlying_sock: {e}");
                                    0
                                });
                            // Send source packet to decoder
                            self.receiver_to_decoder
                                .push(DataPacket::SourcePacket(source_packet))
                                .unwrap_or_else(|e| {
                                    eprintln!("ERROR RECEIVER: failed to send source packet via receiver_to_decoder: Buffer is full, dropping packet{e}");
                                });
                        }
                        Packet::ParityPacket(parity_packet) => {
                            // Send parity packet to decoder.
                            self
                                .receiver_to_decoder
                                .push(DataPacket::ParityPacket(parity_packet)).unwrap_or_else(|e| {
                                    panic!("ERROR RECEIVER: failed to send parity packet via receiver_to_decoder: Buffer is full, dropping packet: {e}");
                                });
                        }
                        Packet::FeedbackPacket(feedback_packet) => {
                            // handle feedback
                            let now = Timestamp::now();
                            let tsecr = feedback_packet.tsecr().unwrap();
                            let rtt = now.micros().wrapping_sub(tsecr.micros());
                            let plr = feedback_packet.plr().unwrap();
                            let seqn = feedback_packet.ack_sequence_number().unwrap();

                            // Tell sender that a parity packet of
                            self.sender_seqn_store.set(seqn.into());
                            self.sender_loss_model.lock().unwrap().update(plr);
                            self.sender_delay_model.update(rtt);
                        }
                        Packet::SimpleAck(simpleack_packet) => {
                            let seqn = simpleack_packet.ack_sequence_number().unwrap();
                            self.sender_seqn_store.set(seqn.into()); // TODO: i think this can break when wrapping (maybe fix with window-advance cleanup).
                        }
                    },
                    Err(()) => {
                        println!("WARN: Received malformed packet, ignoring");
                    }
                };
            }

            // 2. check if we have to acknowledge decoded packets:
            while let Ok(seqn) = self.receiver_from_decoder.pop() {
                let simple_ack_packet = SimpleAckPacket::new(seqn);
                self.underlying_sock
                    .send(&simple_ack_packet.bytes)
                    .unwrap_or_else(|e| {
                        eprintln!(
                            "ERROR RECEIVER: failed to send simpleack to underlying_sock: {e}"
                        );
                        0
                    });
            }

            !self.terminate.load(Ordering::Relaxed)
        })
    }
}
