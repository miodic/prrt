#![allow(dead_code)]
#![allow(clippy::type_complexity)]

use std::{
    io::Error,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::{self},
    time::{Duration, Instant},
};
mod constants;
mod controller;
mod decoder;
mod encoder;
mod model;
mod packet;
mod receive_store;
mod receiver;
mod sender;
mod threading;
mod tracing;
pub mod types;

use packet::DataPacket;

use rtrb::{Consumer, Producer, RingBuffer};
use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
use timerfd::{SetTimeFlags, TimerFd, TimerState};

#[cfg(feature = "dtls")]
use crate::types::socket::DtlsThread;
use crate::{
    constants::{OS_THREAD_PRIORITY, PRRT_TICK_DURATION, RINGBUFFER_CAPACITY},
    controller::{ControllerMessage, ControllerTracing},
    decoder::DecoderTracing,
    encoder::{EncoderTracing, block_encoder::CodeBlock},
    model::ChannelDelayModel,
    packet::{ParityPacket, application::ApplicationPacket},
    receive_store::{ReceiveStoreTracing, block_decoder::BlockDecoder},
    receiver::ReceiverTracing,
    sender::{SenderTracing, SourcePacketOrBlock},
    tracing::Traces,
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, socket::UnderlyingSock},
};

pub struct Sock {
    underlying_sock: Arc<UnderlyingSock>,
    sender_thread: thread::JoinHandle<SenderTracing>,
    receiver_thread: thread::JoinHandle<ReceiverTracing>,
    controller_thread: thread::JoinHandle<ControllerTracing>,
    encoder_thread: thread::JoinHandle<EncoderTracing>,
    decoder_thread: thread::JoinHandle<DecoderTracing>,
    receive_store_thread: thread::JoinHandle<ReceiveStoreTracing>,
    #[cfg(feature = "dtls")]
    dtls_thread: thread::JoinHandle<()>,
    app_to_controller: Producer<ControllerMessage>,
    app_from_receive_store: Consumer<Vec<u8>>,
    terminate: Arc<AtomicBool>,
    receiver_delivery_count: Arc<AtomicU64>,
    timer: TimerFd,
}

// TODO: do the proper error handling for PRRT
#[derive(Debug)]
pub enum ReceiveError {
    Timeout,
    Terminated,
}

impl Sock {
    /// Creates a PRRT socket configured for sending data.
    ///
    /// Initializes underlying sockets, worker threads, and sets initial network constraints.
    ///
    /// Args:
    ///   local_addr: The local address to bind the socket to.
    ///   remote_addr: The target address to send data to.
    ///   plr: The application target loss rate.
    ///   delay: The application target delay constraint.
    ///
    /// Returns:
    ///   A Result containing the initialized `Sock` or an IO `Error`.
    pub fn new_sender(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
        plr: f64,
        delay: Duration,
    ) -> Result<Self, Error> {
        let s = UnderlyingSock::new_sender(local_addr, remote_addr)?;

        #[cfg(feature = "dtls")]
        let s = Self::initialize_prrt(s.0, s.1);
        #[cfg(not(feature = "dtls"))]
        let s = Self::initialize_prrt(s);

        match s {
            Ok(mut s) => {
                s.update_constraints(plr, delay);
                Ok(s)
            }
            Err(e) => Err(e),
        }
    }

    /// Creates a PRRT socket configured for receiving data.
    ///
    /// Initializes underlying sockets and worker threads. Blocks during connection setup.
    /// You can also send packets from this socket, make sure to receiver_sock.update_constraints() before sending data.
    ///
    /// Args:
    ///   local_addr: The local address to bind the socket to.
    ///   remote_addr: The remote address to accept data from.
    ///
    /// Returns:
    ///   A Result containing the initialized `Sock` or an IO `Error`.
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_receiver(local_addr, remote_addr)?;

        #[cfg(feature = "dtls")]
        let s = Self::initialize_prrt(s.0, s.1);
        #[cfg(not(feature = "dtls"))]
        let s = Self::initialize_prrt(s);

        s
    }

    /// Updates the network constraints of the active socket.
    ///
    /// Pushes the new configuration state asynchronously to the controller thread.
    ///
    /// Args:
    ///   plr: The new application target loss rate.
    ///   delay: The new application target delay constraint.
    pub fn update_constraints(&mut self, plr: f64, delay: Duration) {
        self.app_to_controller
            .push(ControllerMessage::Configuration((plr, delay)))
            .unwrap_or_else(|e| {
                eprintln!(
                    "ERROR SOCKET: Failed to send new configuration via app_to_controller: {e}"
                );
            });
    }

    /// Enqueue a packet for immediate sending.
    ///
    /// Blocks the current thread until the payload is successfully pushed to the PRRT controller,
    /// which should usually be immediate.
    ///
    /// Args:
    ///   bytes: The raw application payload to transmit.
    pub fn send(&mut self, bytes: Vec<u8>) {
        let prrt_recv_time = Timestamp::now();

        let mut message = ControllerMessage::Buffer((bytes, prrt_recv_time));
        loop {
            message = match self.app_to_controller.push(message) {
                Ok(()) => return,
                Err(rtrb::PushError::Full(msg)) => msg,
            };
            let _count = self.timer.read();
        }
    }

    /// Attempts to receive a packet, blocking with timeout.
    ///
    /// Polls the receive buffer and blocks until a packet arrives, the timeout is hit, or the socket terminates.
    ///
    /// Args:
    ///   timeout: The maximum duration to wait for an incoming packet.
    ///
    /// Returns:
    ///   A Result containing the payload bytes, or a `ReceiveError` (Timeout or Terminated).
    pub fn receive_with_timeout(&mut self, timeout: Duration) -> Result<Vec<u8>, ReceiveError> {
        if let Ok(res) = self.app_from_receive_store.pop() {
            self.receiver_delivery_count.fetch_add(1, Ordering::Relaxed);
            Ok(res)
        } else {
            let now = Instant::now();
            loop {
                let _count = self.timer.read();

                if let Ok(res) = self.app_from_receive_store.pop() {
                    self.receiver_delivery_count.fetch_add(1, Ordering::Relaxed);
                    return Ok(res);
                }
                if now.elapsed() > timeout {
                    return Err(ReceiveError::Timeout);
                } else if self.terminate.load(Ordering::Relaxed) {
                    return Err(ReceiveError::Terminated);
                }
            }
        }
    }

    fn initialize_prrt(
        s: UnderlyingSock,
        #[cfg(feature = "dtls")] dtls_thread: DtlsThread,
    ) -> Result<Self, Error> {
        let underlying_sock = Arc::new(s);
        let sender_delay_model = Arc::new(ChannelDelayModel::default());

        let sender_seqn_store = Arc::new(AtomicSequenceNumberStore::new());

        // Dont make this a global, terminate should only shutdown the socket that triggered it.
        let terminate: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        // receiver state
        let receiver_delivery_count: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
        let receiver_undelivered_count: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
        // Sender state
        let sender_e2e_plr: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
        let sender_channel_plr: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));

        // Sending side App -> Controller -> Sender <-> Encoder
        let (app_to_controller, controller_from_app) =
            RingBuffer::<ControllerMessage>::new(RINGBUFFER_CAPACITY);
        let (controller_to_sender, sender_from_controller) =
            RingBuffer::<SourcePacketOrBlock>::new(RINGBUFFER_CAPACITY);

        // (Sender <-> Encoder)
        let (sender_to_encoder, encoder_from_sender) =
            RingBuffer::<(u8, Arc<CodeBlock>)>::new(RINGBUFFER_CAPACITY);
        let (encoder_to_sender, sender_from_encoder) =
            RingBuffer::<(ParityPacket, Option<Timestamp>)>::new(256);

        // Receiving side (receiver <-> decoder) -> App
        let (receiver_to_decoder, receive_store_from_receiver) =
            RingBuffer::<DataPacket>::new(RINGBUFFER_CAPACITY);
        let (receive_store_to_receiver, receiver_from_receive_store) =
            RingBuffer::<(SequenceNumber, u8)>::new(RINGBUFFER_CAPACITY);
        let (receive_store_to_app, app_from_receive_store) =
            RingBuffer::<Vec<u8>>::new(RINGBUFFER_CAPACITY);
        // receive_store <-> decoder
        let (receive_store_to_decoder, decoder_from_receive_store) =
            RingBuffer::<(BlockDecoder, SequenceNumber, u8)>::new(RINGBUFFER_CAPACITY);
        let (decoder_to_receive_store, receive_store_from_decoder) =
            RingBuffer::<(Vec<(usize, ApplicationPacket)>, SequenceNumber, u8)>::new(
                RINGBUFFER_CAPACITY,
            );

        // Start all threads
        #[cfg(feature = "dtls")]
        let dtls_thread = {
            // Run returns a JoinHandle, passing the same terminate flag
            dtls_thread.run(Arc::clone(&terminate))
        };

        let receiver = receiver::Receiver::new(
            underlying_sock.clone(),
            receiver_to_decoder,
            receiver_from_receive_store,
            Arc::clone(&sender_delay_model),
            Arc::clone(&sender_seqn_store),
            Arc::clone(&receiver_delivery_count),
            Arc::clone(&sender_e2e_plr),
            Arc::clone(&sender_channel_plr),
            Arc::clone(&receiver_undelivered_count),
        );
        let receiver_thread = receiver.run(Arc::clone(&terminate));

        let decoder = receive_store::Decoder::new(
            receive_store_from_receiver,
            receive_store_to_receiver,
            receive_store_to_app,
            receive_store_to_decoder,
            receive_store_from_decoder,
            receiver_undelivered_count,
        );
        let receive_store_thread = decoder.run(Arc::clone(&terminate));

        let decoder = decoder::Decoder::new(decoder_from_receive_store, decoder_to_receive_store);
        let decoder_thread = decoder.run(Arc::clone(&terminate));

        let encoder = encoder::Encoder::new(encoder_from_sender, encoder_to_sender);
        let encoder_thread = encoder.run(Arc::clone(&terminate));

        let sender = sender::Sender::new(
            sender_from_controller,
            sender_from_encoder,
            sender_to_encoder,
            underlying_sock.clone(),
            Arc::clone(&sender_seqn_store),
        );
        let sender_thread = sender.run(Arc::clone(&terminate));

        let controller = controller::Controller::new(
            controller_from_app,
            controller_to_sender,
            sender_seqn_store,
            sender_delay_model,
            Arc::clone(&sender_e2e_plr),
            sender_channel_plr,
        );
        let controller_thread = controller.run(Arc::clone(&terminate));

        match set_current_thread_priority(ThreadPriority::Crossplatform(
            ThreadPriorityValue::try_from(OS_THREAD_PRIORITY).unwrap(),
        )) {
            Ok(_) => (),
            Err(e) => eprintln!("WARN: Could not set thread priority of PRRT-app: {e}",),
        };

        // Timer is used in sock.receive
        let mut timer = match TimerFd::new_custom(timerfd::ClockId::Monotonic, false, false) {
            Ok(fd) => fd,
            Err(e) => panic!("FATAL: Could not create TimerFd for PRRT-app: {e}",),
        };
        timer.set_state(
            TimerState::Periodic {
                current: Duration::from_micros(1), // not 0, TODO: investigate phase-offsetting the threads to minimize latency.
                interval: PRRT_TICK_DURATION,
            },
            SetTimeFlags::Default,
        );

        Ok(Self {
            underlying_sock,
            sender_thread,
            receiver_thread,
            controller_thread,
            encoder_thread,
            decoder_thread,
            receive_store_thread,
            #[cfg(feature = "dtls")]
            dtls_thread,
            app_to_controller,
            app_from_receive_store,
            terminate,
            receiver_delivery_count,
            timer,
        })
    }

    /// Shuts down the PRRT socket and cleans up resources.
    ///
    /// Signals all worker threads to terminate, waits for them to join, and optionally collects and writes trace data to disk.
    pub fn close(self) {
        self.terminate
            .store(true, std::sync::atomic::Ordering::Relaxed);

        #[cfg(feature = "dtls")]
        self.dtls_thread.join().unwrap();

        let receiver_traces: ReceiverTracing = self.receiver_thread.join().unwrap();
        let sender_traces: SenderTracing = self.sender_thread.join().unwrap();
        let controller_traces: ControllerTracing = self.controller_thread.join().unwrap();
        let encoder_traces: EncoderTracing = self.encoder_thread.join().unwrap();
        let decoder_traces: DecoderTracing = self.decoder_thread.join().unwrap();
        let receive_store_traces: ReceiveStoreTracing = self.receive_store_thread.join().unwrap();

        drop(self.underlying_sock);
        drop(self.app_to_controller);
        drop(self.app_from_receive_store);

        let traces = Traces::new(
            receiver_traces,
            sender_traces,
            controller_traces,
            encoder_traces,
            receive_store_traces,
            decoder_traces,
        );
        traces.print_stats();
        let trace_dir = std::env::var("PRRT_TRACE_DIR").unwrap_or_else(|_| "traces".to_string());
        traces.dump_all_csv(&trace_dir);

        // eprintln!("socket closed successfully");
    }
}
