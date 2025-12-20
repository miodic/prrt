use crate::constants::PRRT_TICK_DURATION_MICROS;
use crate::controller::ControllerTracing;
use crate::decoder::DecoderTracing;
use crate::encoder::EncoderTracing;
use crate::receive_store::ReceiveStoreTracing;
use crate::receiver::ReceiverTracing;
use crate::sender::SenderTracing;

/// Unified Traces struct
/// this collects the individual thread traces, and implements the main interface for interacting with them
/// It currently can
/// - print basic statistics to stdout
/// - export the traces
///
/// AI Disclaimer: The tracing system (TracePoint, Traces) implementation was mostly generated with AI (Claude Sonnet 4.5)
/// and then manually revised and tested.
pub struct Traces {
    pub receiver: ReceiverTracing,
    pub sender: SenderTracing,
    pub controller: ControllerTracing,
    pub encoder: EncoderTracing,
    pub receive_store: ReceiveStoreTracing,
    pub decoder: DecoderTracing,
}

impl Traces {
    pub fn new(
        receiver: ReceiverTracing,
        sender: SenderTracing,
        controller: ControllerTracing,
        encoder: EncoderTracing,
        receive_store: ReceiveStoreTracing,
        decoder: DecoderTracing,
    ) -> Self {
        Self {
            receiver,
            sender,
            controller,
            encoder,
            receive_store,
            decoder,
        }
    }

    pub fn print_stats(&self) {
        #[cfg(feature = "tracing")]
        {
            println!("PRRT Socket Stats:");
            // Controller
            if let Some(stats) = Self::compute_task_stats(
                self.controller.task_start.get(),
                self.controller.task_end.get(),
                &self.controller.thread_name,
            ) {
                let drops = Self::count_controller_drops(&self.controller);
                Self::print_thread_stats(&self.controller.thread_name, &stats, drops);
            }
            // Sender
            if let Some(stats) = Self::compute_task_stats(
                self.sender.task_start.get(),
                self.sender.task_end.get(),
                &self.sender.thread_name,
            ) {
                let drops = Self::count_sender_drops(&self.sender);
                Self::print_thread_stats(&self.sender.thread_name, &stats, drops);
            }
            // encoder
            if let Some(stats) = Self::compute_task_stats(
                self.encoder.task_start.get(),
                self.encoder.task_end.get(),
                &self.encoder.thread_name,
            ) {
                let drops = Self::count_encoder_drops(&self.encoder);
                Self::print_thread_stats(&self.encoder.thread_name, &stats, drops);
            }
            // receiver
            if let Some(stats) = Self::compute_task_stats(
                self.receiver.task_start.get(),
                self.receiver.task_end.get(),
                &self.receiver.thread_name,
            ) {
                let drops = Self::count_receiver_drops(&self.receiver);
                Self::print_thread_stats(&self.receiver.thread_name, &stats, drops);
            }
            // receive_store
            if let Some(stats) = Self::compute_task_stats(
                self.receive_store.task_start.get(),
                self.receive_store.task_end.get(),
                &self.receive_store.thread_name,
            ) {
                let drops = Self::count_receive_store_drops(&self.receive_store);
                Self::print_thread_stats(&self.receive_store.thread_name, &stats, drops);
            }
            // decoder
            if let Some(stats) = Self::compute_task_stats(
                self.decoder.task_start.get(),
                self.decoder.task_end.get(),
                &self.decoder.thread_name,
            ) {
                let drops = Self::count_decoder_drops(&self.decoder);
                Self::print_thread_stats(&self.decoder.thread_name, &stats, drops);
            }
        }
    }

    fn count_receiver_drops(tracing: &ReceiverTracing) -> usize {
        tracing.receiver_to_decoder_source_drops.get().len()
            + tracing.receiver_to_decoder_parity_drops.get().len()
    }
    fn count_sender_drops(tracing: &SenderTracing) -> usize {
        tracing.sender_to_encoder_drops.get().len()
    }
    fn count_controller_drops(tracing: &ControllerTracing) -> usize {
        tracing.controller_to_sender_sp_drops.get().len()
            + tracing.controller_to_sender_block_drops.get().len()
    }
    fn count_encoder_drops(tracing: &EncoderTracing) -> usize {
        tracing.encoder_to_sender_drops.get().len()
    }
    fn count_receive_store_drops(tracing: &ReceiveStoreTracing) -> usize {
        tracing.receive_store_to_app_drops.get().len()
            + tracing.receive_store_to_receiver_drops.get().len()
    }
    fn count_decoder_drops(tracing: &DecoderTracing) -> usize {
        tracing.decoder_to_receive_store_drops.get().len()
    }

    fn compute_task_stats(starts: &[u64], ends: &[u64], thread_name: &str) -> Option<TaskStats> {
        let count = starts.len().min(ends.len());
        if count == 0 {
            println!("Warning: No task data for thread '{}'", thread_name);
            return None;
        }

        let mut durations: Vec<u64> = starts
            .iter()
            .zip(ends.iter())
            .take(count)
            .map(|(start, end)| end.saturating_sub(*start))
            .collect();

        if durations.is_empty() {
            return None;
        }

        let sum: u64 = durations.iter().sum();
        let mean = sum as f64 / durations.len() as f64;

        let variance: f64 = durations
            .iter()
            .map(|&d| {
                let diff = d as f64 - mean;
                diff * diff
            })
            .sum::<f64>()
            / durations.len() as f64;
        let std_dev = variance.sqrt();

        durations.sort_unstable();
        let p99 = Self::percentile(&durations, 99.0);

        Some(TaskStats {
            mean,
            std_dev,
            p99,
            count,
        })
    }

    fn percentile(sorted_data: &[u64], pct: f64) -> u64 {
        if sorted_data.is_empty() {
            return 0;
        }

        let len = sorted_data.len();
        if len == 1 {
            return sorted_data[0];
        }

        let rank = (pct / 100.0) * (len - 1) as f64;
        let lower_idx = rank.floor() as usize;
        let upper_idx = rank.ceil() as usize;
        let fraction = rank - rank.floor();

        let lower = sorted_data[lower_idx] as f64;
        let upper = sorted_data[upper_idx] as f64;

        (lower + (upper - lower) * fraction) as u64
    }

    fn print_thread_stats(thread_name: &str, stats: &TaskStats, drop_count: usize) {
        println!(
            "{}\tSamples: {}, duty={: >6.2}% | Mean={:.2}µs | Std-dev={:.2}µs | 99%={:.2} µs | Drops={}",
            thread_name,
            stats.count,
            stats.mean / 10.0 / PRRT_TICK_DURATION_MICROS as f64,
            stats.mean / 1000.0,
            stats.std_dev / 1000.0,
            stats.p99 as f64 / 1000.0,
            drop_count
        );
    }
    #[cfg(feature = "tracing")]
    pub fn dump_all_csv(&self, base_path: &str) {
        let path = std::path::Path::new(base_path);

        rayon::scope(|s| {
            s.spawn(|_| self.controller.dump_all(&path.join("controller")));
            s.spawn(|_| self.sender.dump_all(&path.join("sender")));
            s.spawn(|_| self.encoder.dump_all(&path.join("encoder")));
            s.spawn(|_| self.receiver.dump_all(&path.join("receiver")));
            s.spawn(|_| self.receive_store.dump_all(&path.join("receive_store")));
            s.spawn(|_| self.decoder.dump_all(&path.join("decoder")));
        });

        println!("Traces dumped to {}", base_path);
    }
    #[cfg(not(feature = "tracing"))]
    pub fn dump_all_csv(&self, _base_path: &str) {}
}

struct TaskStats {
    mean: f64,
    std_dev: f64,
    p99: u64,
    count: usize,
}
