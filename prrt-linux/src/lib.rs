#![allow(dead_code)]
#![allow(clippy::type_complexity)]

pub(crate) mod constants;
pub(crate) mod controller_linux;
pub(crate) mod decoder_linux;
pub(crate) mod encoder_linux;
pub(crate) mod protocol_time;
pub(crate) mod receive_store_linux;
pub(crate) mod receiver;
pub(crate) mod sender;
pub(crate) mod socket;
pub(crate) mod threading;
pub(crate) mod tracing_linux;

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

use rtrb::{Consumer, Producer, RingBuffer};
use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
use timerfd::{SetTimeFlags, TimerFd, TimerState};

use prrt_core::{
    controller::ControllerMessage,
    encoder::block_encoder::CodeBlock,
    model::ChannelDelayModel,
    packet::{DataPacket, ParityPacket, SourcePacket},
    receive_store::block_decoder::BlockDecoder,
    sender::SourcePacketOrBlock,
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp, cache::{GlobalBufferPool, PacketBufferAllocator, TxDatagram}},
};

#[cfg(feature = "dtls")]
use crate::socket::DtlsThread;

use crate::{
    constants::{OS_THREAD_PRIORITY, PRRT_TICK_DURATION, RINGBUFFER_CAPACITY},
    controller_linux::ControllerRunner,
    decoder_linux::DecoderRunner,
    encoder_linux::EncoderRunner,
    protocol_time::{ClockState, ProtocolTime},
    receive_store_linux::ReceiveStoreRunner,
    receiver::ReceiverRunner,
    sender::SenderRunner,
    socket::UnderlyingSock,
};

pub struct Sock {
    underlying_sock: Arc<UnderlyingSock>,
    sender_thread: thread::JoinHandle<()>,
    receiver_thread: thread::JoinHandle<()>,
    controller_thread: thread::JoinHandle<()>,
    encoder_thread: thread::JoinHandle<()>,
    decoder_thread: thread::JoinHandle<()>,
    receive_store_thread: thread::JoinHandle<()>,
    #[cfg(feature = "tracing")]
    tracing_thread: thread::JoinHandle<()>,
    #[cfg(feature = "dtls")]
    dtls_thread: thread::JoinHandle<()>,
    app_to_controller: Producer<ControllerMessage>,
    app_from_receive_store: Consumer<Arc<SourcePacket>>,
    terminate: Arc<AtomicBool>,
    receiver_delivery_count: Arc<AtomicU64>,
    timer: TimerFd,
    tx_pool: Option<Arc<GlobalBufferPool>>,
    rx_pool: Option<Arc<GlobalBufferPool>>,
    parity_pool: Option<Arc<GlobalBufferPool>>,
    tx_allocator: Option<PacketBufferAllocator>,
}

#[derive(Debug)]
pub enum ReceiveError {
    Timeout,
    Terminated,
}

impl Sock {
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
                s.init_tx();
                Ok(s)
            }
            Err(e) => Err(e),
        }
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_receiver(local_addr, remote_addr)?;

        #[cfg(feature = "dtls")]
        let s = Self::initialize_prrt(s.0, s.1);
        #[cfg(not(feature = "dtls"))]
        let s = Self::initialize_prrt(s);
        
        match s {
            Ok(mut s) => {
                s.init_rx();
                Ok(s)
            },
            Err(e) => Err(e),
        }
    }

    fn init_tx(&mut self) {
        if self.tx_pool.is_none() {
            self.tx_pool = Some(GlobalBufferPool::new());
        }
        if self.parity_pool.is_none() {
            self.parity_pool = Some(GlobalBufferPool::new());
        }
    }

    fn init_rx(&mut self) {
        if self.rx_pool.is_none() {
            self.rx_pool = Some(GlobalBufferPool::new());
        }
    }

    pub fn update_constraints(&mut self, plr: f64, delay: Duration) {
        self.app_to_controller
            .push(ControllerMessage::Configuration((plr, delay)))
            .unwrap_or_else(|e| {
                eprintln!("ERROR SOCKET: Failed to send new configuration via app_to_controller: {e}");
            });
    }

    pub fn get_tx_buffer(&mut self) -> Option<TxDatagram> {
        if self.tx_allocator.is_none() {
            self.tx_allocator = Some(PacketBufferAllocator::new(self.tx_pool.as_ref().unwrap()));
        }
        self.tx_allocator.as_mut().unwrap().get_tx_buffer()
    }

    pub fn send(&mut self, datagram: TxDatagram) {
        let prrt_recv_time = ProtocolTime::now();

        let mut message = ControllerMessage::Buffer((datagram, prrt_recv_time));
        loop {
            message = match self.app_to_controller.push(message) {
                Ok(()) => return,
                Err(rtrb::PushError::Full(msg)) => msg,
            };
            let _count = self.timer.read();
        }
    }

    pub fn receive_with_timeout(&mut self, timeout: Duration) -> Result<Arc<SourcePacket>, ReceiveError> {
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
        let rx_pool = GlobalBufferPool::new();
        let parity_pool = GlobalBufferPool::new();

        let underlying_sock = Arc::new(s);
        let sender_delay_model = Arc::new(ChannelDelayModel::default());
        let sender_seqn_store = Arc::new(AtomicSequenceNumberStore::new());
        let clock_state = Arc::new(ClockState::new());

        let terminate: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        let receiver_delivery_count: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
        let receiver_undelivered_count: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
        let sender_e2e_plr: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
        let sender_channel_plr: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));

        // rtrb ringbuffers
        let (app_to_controller, controller_from_app) = RingBuffer::<ControllerMessage>::new(RINGBUFFER_CAPACITY);
        let (controller_to_sender, sender_from_controller) = RingBuffer::<SourcePacketOrBlock>::new(RINGBUFFER_CAPACITY);
        let (sender_to_encoder, encoder_from_sender) = RingBuffer::<(u8, Arc<CodeBlock>)>::new(RINGBUFFER_CAPACITY);
        let (encoder_to_sender, sender_from_encoder) = RingBuffer::<(ParityPacket, Option<Timestamp>)>::new(256);
        let (receiver_to_receive_store, receive_store_from_receiver) = RingBuffer::<DataPacket>::new(RINGBUFFER_CAPACITY);
        let (receive_store_to_receiver, receiver_from_receive_store) = RingBuffer::<(SequenceNumber, u8)>::new(RINGBUFFER_CAPACITY);
        let (receive_store_to_app, app_from_receive_store) = RingBuffer::<Arc<SourcePacket>>::new(RINGBUFFER_CAPACITY);
        let (receive_store_to_decoder, decoder_from_receive_store) = RingBuffer::<(BlockDecoder, SequenceNumber, u8)>::new(RINGBUFFER_CAPACITY);
        let (decoder_to_receive_store, receive_store_from_decoder) = RingBuffer::<(Vec<(usize, SourcePacket)>, SequenceNumber, u8)>::new(RINGBUFFER_CAPACITY);

        #[cfg(feature = "dtls")]
        let dtls_thread = dtls_thread.run(Arc::clone(&terminate));

        #[cfg(feature = "tracing")]
        let (
            sender_tracing_prod,
            receiver_tracing_prod,
            controller_tracing_prod,
            receive_store_tracing_prod,
            encoder_tracing_prod,
            decoder_tracing_prod,
            tracing_thread
        ) = crate::tracing_linux::init_tracing(Arc::clone(&terminate))?;
        
        let receiver = ReceiverRunner::new(
            underlying_sock.clone(),
            receiver_to_receive_store,
            #[cfg(feature = "tracing")] receiver_tracing_prod,
            receiver_from_receive_store,
            Arc::clone(&sender_delay_model),
            Arc::clone(&sender_seqn_store),
            Arc::clone(&receiver_delivery_count),
            Arc::clone(&sender_e2e_plr),
            Arc::clone(&sender_channel_plr),
            Arc::clone(&receiver_undelivered_count),
            Arc::clone(&clock_state),
            PacketBufferAllocator::new(&Arc::clone(&rx_pool)),
        );
        let receiver_thread = receiver.run(Arc::clone(&terminate));

        let receive_store = ReceiveStoreRunner::new(
            receive_store_from_receiver,
            receive_store_to_receiver,
            receive_store_to_app,
            receive_store_to_decoder,
            receive_store_from_decoder,
            #[cfg(feature = "tracing")] receive_store_tracing_prod,
            Arc::clone(&receiver_undelivered_count),
        );
        let receive_store_thread = receive_store.run(Arc::clone(&terminate));

        let decoder = DecoderRunner::new(
            decoder_from_receive_store, 
            decoder_to_receive_store,
            #[cfg(feature = "tracing")] decoder_tracing_prod,
        );
        let decoder_thread = decoder.run(Arc::clone(&terminate));

        let encoder = EncoderRunner::new(
            encoder_from_sender, 
            encoder_to_sender,
            PacketBufferAllocator::new(&Arc::clone(&parity_pool)),
            #[cfg(feature = "tracing")] encoder_tracing_prod,
        );
        let encoder_thread = encoder.run(Arc::clone(&terminate));

        let sender = SenderRunner::new(
            sender_from_controller,
            sender_from_encoder,
            sender_to_encoder,
            #[cfg(feature = "tracing")] sender_tracing_prod,
            underlying_sock.clone(),
            Arc::clone(&sender_seqn_store),
        );
        let sender_thread = sender.run(Arc::clone(&terminate));

        let controller = ControllerRunner::new(
            controller_from_app,
            controller_to_sender,
            #[cfg(feature = "tracing")] controller_tracing_prod,
            Arc::clone(&sender_seqn_store),
            Arc::clone(&sender_delay_model),
            Arc::clone(&sender_e2e_plr),
            Arc::clone(&sender_channel_plr),
            Arc::clone(&clock_state),
        );
        let controller_thread = controller.run(Arc::clone(&terminate));

        match set_current_thread_priority(ThreadPriority::Crossplatform(
            ThreadPriorityValue::try_from(OS_THREAD_PRIORITY).unwrap(),
        )) {
            Ok(_) => (),
            Err(e) => eprintln!("WARN: Could not set thread priority of PRRT-app: {e}"),
        };

        let mut timer = match TimerFd::new_custom(timerfd::ClockId::Monotonic, false, false) {
            Ok(fd) => fd,
            Err(e) => panic!("FATAL: Could not create TimerFd for PRRT-app: {e}"),
        };
        timer.set_state(
            TimerState::Periodic {
                current: Duration::from_micros(1),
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
            #[cfg(feature = "tracing")]
            tracing_thread,
            #[cfg(feature = "dtls")]
            dtls_thread,
            app_to_controller,
            app_from_receive_store,
            terminate,
            receiver_delivery_count,
            timer,
            tx_pool: None,
            rx_pool: None,
            parity_pool: None,
            tx_allocator: None,
        })
    }

    pub fn close(self) {
        self.terminate.store(true, Ordering::Relaxed);

        #[cfg(feature = "dtls")]
        self.dtls_thread.join().unwrap();

        self.receiver_thread.join().unwrap();
        self.sender_thread.join().unwrap();
        self.controller_thread.join().unwrap();
        self.encoder_thread.join().unwrap();
        self.decoder_thread.join().unwrap();
        self.receive_store_thread.join().unwrap();
        
        #[cfg(feature = "tracing")]
        self.tracing_thread.join().unwrap();
    }
}