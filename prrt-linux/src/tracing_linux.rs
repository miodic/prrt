use std::{
    fs::File, io::{self, Write}, path::PathBuf, sync::{
        Arc, atomic::{AtomicBool, Ordering}
    }, thread::JoinHandle
};

use rtrb::{Consumer, Producer, RingBuffer};

use prrt_core::{
    controller::ControllerTracingOutbox,
    decoder::DecoderTracingOutbox,
    encoder::EncoderTracingOutbox,
    receive_store::ReceiveStoreTracingOutbox,
    receiver::ReceiverTracingOutbox,
    sender::SenderTracingOutbox,
};

use crate::{
    constants::{PRRT_TICK_DURATION, TRACE_BASE_DIR},
    threading::spawn_thread_with_timer,
};

const TRACING_QUEUE_CAPACITY: usize = 1024;
const INITIAL_PREALLOCATED_BUFFERS: usize = 16;

/// Trait for outboxes to clear their internal collections without dropping capacity.
pub trait ClearAndNew {
    fn clear_all(&mut self);
    fn new_preallocated() -> Self;
}

// -----------------------------------------------------------------------------
// Clearable Implementations for Core Tracing Outboxes
// -----------------------------------------------------------------------------

impl ClearAndNew for SenderTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}
impl ClearAndNew for ReceiverTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}
impl ClearAndNew for ControllerTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}
impl ClearAndNew for ReceiveStoreTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}
impl ClearAndNew for EncoderTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}
impl ClearAndNew for DecoderTracingOutbox {
    fn clear_all(&mut self) { self.clear(); }
    fn new_preallocated() -> Self {Self::new()}
}

/// Abstraction for a struct that holds multiple dedicated writers (e.g., File, Socket)
/// and knows how to manually iterate and write out a specific component's outbox.
pub trait WriteBatch<T> {
    fn write_batch(&mut self, outbox: &T) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
}

// -----------------------------------------------------------------------------
// SPSC Hot-Path Producer
// -----------------------------------------------------------------------------

pub struct TracingProducer<T: ClearAndNew> {
    empty_rx: Consumer<Box<T>>,
    full_tx: Producer<Box<T>>,
    pub current_tick: Box<T>,
}

impl<T: ClearAndNew> TracingProducer<T> {
    pub fn flush_tick(&mut self) {
        let mut next_buffer = match self.empty_rx.pop() {
            Ok(buffer) => buffer,
            Err(_) => Box::new(T::new_preallocated()),
        };

        std::mem::swap(&mut self.current_tick, &mut next_buffer);

        if self.full_tx.push(next_buffer).is_err() {
            self.current_tick.clear_all();
        }
    }
}

// -----------------------------------------------------------------------------
// Component Pipeline & Central Worker
// -----------------------------------------------------------------------------

pub struct TracingPipeline<T: ClearAndNew, W: WriteBatch<T>> {
    full_rx: Consumer<Box<T>>,
    empty_tx: Producer<Box<T>>,
    writer: W,
}

impl<T: ClearAndNew, W: WriteBatch<T>> TracingPipeline<T, W> {
    fn process_batch(&mut self) -> io::Result<()> {
        while let Ok(mut full_buffer) = self.full_rx.pop() {
            self.writer.write_batch(&full_buffer)?;
            full_buffer.clear_all();
            let _ = self.empty_tx.push(full_buffer);
        }
        self.writer.flush()?;
        Ok(())
    }
}

pub struct CentralTracingWorker<SW, RW, CW, RSW, EW, DW>
where
    SW: WriteBatch<SenderTracingOutbox> + Send + 'static,
    RW: WriteBatch<ReceiverTracingOutbox> + Send + 'static,
    CW: WriteBatch<ControllerTracingOutbox> + Send + 'static,
    RSW: WriteBatch<ReceiveStoreTracingOutbox> + Send + 'static,
    EW: WriteBatch<EncoderTracingOutbox> + Send + 'static,
    DW: WriteBatch<DecoderTracingOutbox> + Send + 'static,
{
    sender_pipeline: TracingPipeline<SenderTracingOutbox, SW>,
    receiver_pipeline: TracingPipeline<ReceiverTracingOutbox, RW>,
    controller_pipeline: TracingPipeline<ControllerTracingOutbox, CW>,
    receive_store_pipeline: TracingPipeline<ReceiveStoreTracingOutbox, RSW>,
    encoder_pipeline: TracingPipeline<EncoderTracingOutbox, EW>,
    decoder_pipeline: TracingPipeline<DecoderTracingOutbox, DW>,
}

impl<SW, RW, CW, RSW, EW, DW> CentralTracingWorker<SW, RW, CW, RSW, EW, DW>
where
    SW: WriteBatch<SenderTracingOutbox> + Send + 'static,
    RW: WriteBatch<ReceiverTracingOutbox> + Send + 'static,
    CW: WriteBatch<ControllerTracingOutbox> + Send + 'static,
    RSW: WriteBatch<ReceiveStoreTracingOutbox> + Send + 'static,
    EW: WriteBatch<EncoderTracingOutbox> + Send + 'static,
    DW: WriteBatch<DecoderTracingOutbox> + Send + 'static,
{
    pub fn new(
        sender_pipeline: TracingPipeline<SenderTracingOutbox, SW>,
        receiver_pipeline: TracingPipeline<ReceiverTracingOutbox, RW>,
        controller_pipeline: TracingPipeline<ControllerTracingOutbox, CW>,
        receive_store_pipeline: TracingPipeline<ReceiveStoreTracingOutbox, RSW>,
        encoder_pipeline: TracingPipeline<EncoderTracingOutbox, EW>,
        decoder_pipeline: TracingPipeline<DecoderTracingOutbox, DW>,
    ) -> Self {
        Self {
            sender_pipeline,
            receiver_pipeline,
            controller_pipeline,
            receive_store_pipeline,
            encoder_pipeline,
            decoder_pipeline,
        }
    }

    pub fn run(mut self, terminate: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn_thread_with_timer("PRRT-tracing", PRRT_TICK_DURATION, move |mut timer| {
            loop {
                let _count = timer.read();

                let _ = self.sender_pipeline.process_batch();
                let _ = self.receiver_pipeline.process_batch();
                let _ = self.controller_pipeline.process_batch();
                let _ = self.receive_store_pipeline.process_batch();
                let _ = self.encoder_pipeline.process_batch();
                let _ = self.decoder_pipeline.process_batch();

                if terminate.load(Ordering::Relaxed) {
                    break;
                }
            }

            // Final drain
            let _ = self.sender_pipeline.process_batch();
            let _ = self.receiver_pipeline.process_batch();
            let _ = self.controller_pipeline.process_batch();
            let _ = self.receive_store_pipeline.process_batch();
            let _ = self.encoder_pipeline.process_batch();
            let _ = self.decoder_pipeline.process_batch();
        })
    }
}

pub fn setup_tracing_pipeline<T, W>(
    writer: W,
) -> (TracingProducer<T>, TracingPipeline<T, W>)
where
    T: ClearAndNew + Send + 'static,
    W: WriteBatch<T> + Send + 'static,
{
    let (full_tx, full_rx) = RingBuffer::<Box<T>>::new(TRACING_QUEUE_CAPACITY);
    let (mut empty_tx, empty_rx) = RingBuffer::<Box<T>>::new(TRACING_QUEUE_CAPACITY);

    for _ in 0..INITIAL_PREALLOCATED_BUFFERS {
        let _ = empty_tx.push(Box::new(T::new_preallocated()));
    }

    let producer = TracingProducer { empty_rx, full_tx, current_tick: Box::new(T::new_preallocated()) };
    let pipeline = TracingPipeline { full_rx, empty_tx, writer };

    (producer, pipeline)
}

// -----------------------------------------------------------------------------
// Initialization
// -----------------------------------------------------------------------------

#[allow(clippy::type_complexity)]
pub fn init_tracing(
    terminate: Arc<AtomicBool>,
) -> io::Result<(
    TracingProducer<SenderTracingOutbox>,
    TracingProducer<ReceiverTracingOutbox>,
    TracingProducer<ControllerTracingOutbox>,
    TracingProducer<ReceiveStoreTracingOutbox>,
    TracingProducer<EncoderTracingOutbox>,
    TracingProducer<DecoderTracingOutbox>,
    JoinHandle<()>,
)> {
    let sbp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("sender");
    std::fs::create_dir_all(&sbp)?;
    let s_writer = SenderWriters {
        source_scheduled: File::create(sbp.join("sender_source.csv"))?,
        parity_scheduled: File::create(sbp.join("sender_parity.csv"))?,
        encoding_scheduled: File::create(sbp.join("sender_encoding.csv"))?,
        tw_advance_start: File::create(sbp.join("sender_tw_start.csv"))?,
        tw_advance_end: File::create(sbp.join("sender_tw_end.csv"))?,
        tw_cascade: File::create(sbp.join("sender_tw_cascade.csv"))?,
    };
    let rbp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("receiver");
    std::fs::create_dir_all(&rbp)?;
    let r_writer = ReceiverWriters {
        source_received: File::create(rbp.join("receiver_source.csv"))?,
        parity_received: File::create(rbp.join("receiver_parity.csv"))?,
        feedback_received: File::create(rbp.join("receiver_feedback.csv"))?,
        block_ack_received: File::create(rbp.join("receiver_block_ack.csv"))?,
    };
    let cbp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("controller");
    std::fs::create_dir_all(&cbp)?;
    let c_writer = ControllerWriters {
        source_packet_received: File::create(cbp.join("controller_source_packet_received.csv"))?,
        schedule_update_k: File::create(cbp.join("controller_schedule_update_k.csv"))?,
        schedule_update_p: File::create(cbp.join("controller_schedule_update_p.csv"))?,
        schedule_update_np: File::create(cbp.join("controller_schedule_update_np.csv"))?,
        schedule_update_ri: File::create(cbp.join("controller_schedule_update_ri.csv"))?,
        e2e_erasure_rate: File::create(cbp.join("controller_e2e_erasure_rate.csv"))?,
        local_erasure_rate: File::create(cbp.join("controller_local_erasure_rate.csv"))?,
        schedule_expected_erasure_rate: File::create(cbp.join("controller_schedule_expected_erasure_rate.csv"))?,
        schedule_packet_debt: File::create(cbp.join("controller_schedule_packet_debt.csv"))?,
        corrected_erasure_rate: File::create(cbp.join("controller_corrected_erasure_rate.csv"))?,
        integral_error: File::create(cbp.join("controller_integral_error.csv"))?,
        basis_rate: File::create(cbp.join("controller_basis_rate.csv"))?,
    };
    let rsbp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("receive_store");
    std::fs::create_dir_all(&rsbp)?;
    let rs_writer = ReceiveStoreWriters {
        source_received: File::create(rsbp.join("receive_store_source_received.csv"))?,
        source_delivered: File::create(rsbp.join("receive_store_source_delivered.csv"))?,
        parity_received: File::create(rsbp.join("receive_store_parity_received.csv"))?,
        tw_advance_start: File::create(rsbp.join("receive_store_tw_start.csv"))?,
        tw_advance_end: File::create(rsbp.join("receive_store_tw_end.csv"))?,
        tw_cascade: File::create(rsbp.join("receive_store_tw_cascade.csv"))?,
    };
    let ebp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("encoder");
    std::fs::create_dir_all(&ebp)?;
    let e_writer = EncoderWriters {
        encoding_job_processed: File::create(ebp.join("encoder_encoding_job_processed.csv"))?,
        encoder_to_sender_drops: File::create(ebp.join("encoder_encoder_to_sender_drops.csv"))?,
    };
    let dbp: PathBuf = PathBuf::from(TRACE_BASE_DIR).join("decoder");
    std::fs::create_dir_all(&dbp)?;
    let d_writer = DecoderWriters {
        block_decoded: File::create(dbp.join("decoder_block_decoded.csv"))?,
        decoder_to_receive_store_drops: File::create(dbp.join("decoder_decoder_to_receive_store_drops.csv"))?,
    };

    let (sp, sp_pipe) = setup_tracing_pipeline(s_writer);
    let (rp, rp_pipe) = setup_tracing_pipeline(r_writer);
    let (cp, cp_pipe) = setup_tracing_pipeline(c_writer);
    let (rsp, rsp_pipe) = setup_tracing_pipeline(rs_writer);
    let (ep, ep_pipe) = setup_tracing_pipeline(e_writer);
    let (dp, dp_pipe) = setup_tracing_pipeline(d_writer);

    let worker = CentralTracingWorker::new(sp_pipe, rp_pipe, cp_pipe, rsp_pipe, ep_pipe, dp_pipe);
    let tracing_thread = worker.run(terminate);

    Ok((sp, rp, cp, rsp, ep, dp, tracing_thread))
}

// -----------------------------------------------------------------------------
// Statically Dispatched Writer Implementations
// -----------------------------------------------------------------------------

pub struct SenderWriters<W1, W2, W3, W4, W5, W6> {
    pub source_scheduled: W1,
    pub parity_scheduled: W2,
    pub encoding_scheduled: W3,
    pub tw_advance_start: W4,
    pub tw_advance_end: W5,
    pub tw_cascade: W6,
}

impl<W1: Write, W2: Write, W3: Write, W4: Write, W5: Write, W6: Write> WriteBatch<SenderTracingOutbox> for SenderWriters<W1, W2, W3, W4, W5, W6> {
    fn write_batch(&mut self, outbox: &SenderTracingOutbox) -> io::Result<()> {
        for (now, seq) in &outbox.source_scheduled { writeln!(&mut self.source_scheduled, "{now},{seq}")?; }
        for (now, b_seq, k, i) in &outbox.parity_scheduled { writeln!(&mut self.parity_scheduled, "{now},{b_seq},{k},{i}")?; }
        for (now, c, b_seq) in &outbox.encoding_scheduled { writeln!(&mut self.encoding_scheduled, "{now},{c},{b_seq}")?; }
        
        for (start, target) in &outbox.time_wheel.advance_start { writeln!(&mut self.tw_advance_start, "{start},{}", target.micros())?; }
        for (end, expired) in &outbox.time_wheel.advance_end { writeln!(&mut self.tw_advance_end, "{end},{expired}")?; }
        for (lvl, moved) in &outbox.time_wheel.cascade { writeln!(&mut self.tw_cascade, "{lvl},{moved}")?; }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.source_scheduled.flush()?; self.parity_scheduled.flush()?; self.encoding_scheduled.flush()?;
        self.tw_advance_start.flush()?; self.tw_advance_end.flush()?; self.tw_cascade.flush()?;
        Ok(())
    }
}

pub struct ReceiverWriters<W1, W2, W3, W4> {
    pub source_received: W1,
    pub parity_received: W2,
    pub feedback_received: W3,
    pub block_ack_received: W4,
}

impl<W1: Write, W2: Write, W3: Write, W4: Write> WriteBatch<ReceiverTracingOutbox> for ReceiverWriters<W1, W2, W3, W4> {
    fn write_batch(&mut self, outbox: &ReceiverTracingOutbox) -> io::Result<()> {
        for (now, seq) in &outbox.source_received { writeln!(&mut self.source_received, "{now},{seq}")?; }
        for (now, b_seq, k, i) in &outbox.parity_received { writeln!(&mut self.parity_received, "{now},{b_seq},{k},{i}")?; }
        for (now, seq) in &outbox.feedback_received { writeln!(&mut self.feedback_received, "{now},{seq}")?; }
        for (now, seq, k) in &outbox.block_ack_received { writeln!(&mut self.block_ack_received, "{now},{seq},{k}")?; }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.source_received.flush()?; self.parity_received.flush()?;
        self.feedback_received.flush()?; self.block_ack_received.flush()?;
        Ok(())
    }
}

pub struct EncoderWriters<W1, W2> {
    pub encoding_job_processed: W1,
    pub encoder_to_sender_drops: W2,
}

impl<W1: Write, W2: Write> WriteBatch<EncoderTracingOutbox> for EncoderWriters<W1, W2> {
    fn write_batch(&mut self, outbox: &EncoderTracingOutbox) -> io::Result<()> {
        for (now, cycle, base_seq) in &outbox.encoding_job_processed { 
            writeln!(&mut self.encoding_job_processed, "{now},{cycle},{base_seq}")?; 
        }
        for now in &outbox.encoder_to_sender_drops { 
            writeln!(&mut self.encoder_to_sender_drops, "{now}")?; 
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.encoding_job_processed.flush()?; 
        self.encoder_to_sender_drops.flush()?;
        Ok(())
    }
}

pub struct DecoderWriters<W1, W2> {
    pub block_decoded: W1,
    pub decoder_to_receive_store_drops: W2,
}

impl<W1: Write, W2: Write> WriteBatch<DecoderTracingOutbox> for DecoderWriters<W1, W2> {
    fn write_batch(&mut self, outbox: &DecoderTracingOutbox) -> io::Result<()> {
        for (now, base_seq, k) in &outbox.block_decoded { 
            writeln!(&mut self.block_decoded, "{now},{base_seq},{k}")?; 
        }
        for (now, seq) in &outbox.decoder_to_receive_store_drops { 
            writeln!(&mut self.decoder_to_receive_store_drops, "{now},{seq}")?; 
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.block_decoded.flush()?; 
        self.decoder_to_receive_store_drops.flush()?;
        Ok(())
    }
}

pub struct ControllerWriters<W1, W2, W3, W4, W5, W6, W7, W8, W9, W10, W11, W12> {
    pub source_packet_received: W1,
    pub schedule_update_k: W2,
    pub schedule_update_p: W3,
    pub schedule_update_np: W4,
    pub schedule_update_ri: W5,
    pub e2e_erasure_rate: W6,
    pub local_erasure_rate: W7,
    pub schedule_expected_erasure_rate: W8,
    pub schedule_packet_debt: W9,
    pub corrected_erasure_rate: W10,
    pub integral_error: W11,
    pub basis_rate: W12,
}

impl<
    W1: std::io::Write, W2: std::io::Write, W3: std::io::Write, 
    W4: std::io::Write, W5: std::io::Write, W6: std::io::Write, 
    W7: std::io::Write, W8: std::io::Write, W9: std::io::Write, 
    W10: std::io::Write, W11: std::io::Write, W12: std::io::Write
> WriteBatch<ControllerTracingOutbox> for ControllerWriters<W1, W2, W3, W4, W5, W6, W7, W8, W9, W10, W11, W12> {
    
    fn write_batch(&mut self, outbox: &ControllerTracingOutbox) -> std::io::Result<()> {
        for (now, seq) in &outbox.source_packet_received { 
            writeln!(&mut self.source_packet_received, "{now},{seq}")?; 
        }
        for (now, k) in &outbox.schedule_update_k { 
            writeln!(&mut self.schedule_update_k, "{now},{k}")?; 
        }
        for (now, p) in &outbox.schedule_update_p { 
            writeln!(&mut self.schedule_update_p, "{now},{p}")?; 
        }
        for (now, np) in &outbox.schedule_update_np {
            let np_str = np.iter().map(|v| v.to_string()).collect::<Vec<String>>().join(";");
            writeln!(&mut self.schedule_update_np, "{now},{np_str}")?;
        }
        for (now, ri) in &outbox.schedule_update_ri { 
            writeln!(&mut self.schedule_update_ri, "{now},{ri}")?; 
        }
        for (now, rate) in &outbox.e2e_erasure_rate { 
            writeln!(&mut self.e2e_erasure_rate, "{now},{rate}")?; 
        }
        for (now, rate) in &outbox.local_erasure_rate { 
            writeln!(&mut self.local_erasure_rate, "{now},{rate}")?; 
        }
        for (now, rate) in &outbox.schedule_expected_erasure_rate { 
            writeln!(&mut self.schedule_expected_erasure_rate, "{now},{rate}")?; 
        }
        for (now, debt) in &outbox.schedule_packet_debt { 
            writeln!(&mut self.schedule_packet_debt, "{now},{debt}")?; 
        }
        for (now, rate) in &outbox.corrected_erasure_rate { 
            writeln!(&mut self.corrected_erasure_rate, "{now},{rate}")?; 
        }
        for (now, err) in &outbox.integral_error { 
            writeln!(&mut self.integral_error, "{now},{err}")?; 
        }
        for (now, rate) in &outbox.basis_rate { 
            writeln!(&mut self.basis_rate, "{now},{rate}")?; 
        }
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.source_packet_received.flush()?;
        self.schedule_update_k.flush()?;
        self.schedule_update_p.flush()?;
        self.schedule_update_np.flush()?;
        self.schedule_update_ri.flush()?;
        self.e2e_erasure_rate.flush()?;
        self.local_erasure_rate.flush()?;
        self.schedule_expected_erasure_rate.flush()?;
        self.schedule_packet_debt.flush()?;
        self.corrected_erasure_rate.flush()?;
        self.integral_error.flush()?;
        self.basis_rate.flush()?;
        Ok(())
    }
}

pub struct ReceiveStoreWriters<W1, W2, W3, W4, W5, W6> {
    pub source_received: W1,
    pub source_delivered: W2,
    pub parity_received: W3,
    pub tw_advance_start: W4,
    pub tw_advance_end: W5,
    pub tw_cascade: W6,
}

impl<
    W1: std::io::Write, W2: std::io::Write, W3: std::io::Write, 
    W4: std::io::Write, W5: std::io::Write, W6: std::io::Write
> WriteBatch<ReceiveStoreTracingOutbox> for ReceiveStoreWriters<W1, W2, W3, W4, W5, W6> {
    
    fn write_batch(&mut self, outbox: &ReceiveStoreTracingOutbox) -> std::io::Result<()> {
        for (now, seq) in &outbox.source_received { 
            writeln!(&mut self.source_received, "{now},{seq}")?; 
        }
        for (now, seq) in &outbox.source_delivered { 
            writeln!(&mut self.source_delivered, "{now},{seq}")?; 
        }
        for (now, base_seq, k) in &outbox.parity_received { 
            writeln!(&mut self.parity_received, "{now},{base_seq},{k}")?; 
        }
        
        for (start, target) in &outbox.time_wheel.advance_start { 
            writeln!(&mut self.tw_advance_start, "{start},{}", target.micros())?; 
        }
        for (end, expired) in &outbox.time_wheel.advance_end { 
            writeln!(&mut self.tw_advance_end, "{end},{expired}")?; 
        }
        for (lvl, moved) in &outbox.time_wheel.cascade { 
            writeln!(&mut self.tw_cascade, "{lvl},{moved}")?; 
        }
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.source_received.flush()?;
        self.source_delivered.flush()?;
        self.parity_received.flush()?;
        self.tw_advance_start.flush()?;
        self.tw_advance_end.flush()?;
        self.tw_cascade.flush()?;
        Ok(())
    }
}