use crate::{
    constants::{
        RX_MIN_PACKETS, RX_MIN_WINDOW_DURATION_SEC, RX_PPS_ALPHA, RX_PPS_UPDATE_INTERVAL_NS,
    },
    types::{
        SequenceNumber, sequence_number::SeqNInnerType, sequence_number_store::WrappingBitArray,
    },
};
use core::cmp;

pub struct ChannelPlrEstimator<const LEN: usize> {
    // Seq store
    window: WrappingBitArray<LEN>,
    highest_seq: SequenceNumber,
    valid_history_len: usize,

    // PPS
    current_pps_ema: f64,
    last_pps_update_time_ns: u64,
    pending_seq_advance: usize,

    initialized: bool,
}

impl<const LEN: usize> ChannelPlrEstimator<LEN> {
    pub const WINDOW_CAPACITY: usize = WrappingBitArray::<LEN>::BITS;
    const MIN_WINDOW_SAMPLES: usize = RX_MIN_PACKETS as usize; // 30 default
    const TARGET_WINDOW_DURATION_SEC: f64 = RX_MIN_WINDOW_DURATION_SEC; // 20ms default
    const ALPHA_RATE: f64 = RX_PPS_ALPHA;
    const MAX_ACCEPTED_SEQ_JUMP: usize = 20_000;

    pub fn new() -> Self {
        Self {
            window: WrappingBitArray::new(),
            highest_seq: SequenceNumber::default(),
            valid_history_len: 0,

            current_pps_ema: 20.0,
            last_pps_update_time_ns: 0,
            pending_seq_advance: 0,

            initialized: false,
        }
    }

    pub fn update_packet(&mut self, now_ns: u64, seq: SequenceNumber) {
        if !self.initialized {
            self.initialize(now_ns, seq);
            return;
        }

        // 1. Distance Calculation
        let fwd_dist = self.highest_seq.forward_distance_to(seq);
        let fwd_dist_usize = fwd_dist as usize;
        let is_forward = fwd_dist < SequenceNumber::HALF_SPACE;

        if is_forward && fwd_dist_usize > 0 {
            // new packet

            // 1. Check max jump
            if fwd_dist_usize > Self::MAX_ACCEPTED_SEQ_JUMP {
                // yes, skip PPS upate
                self.pending_seq_advance = 0;
                self.last_pps_update_time_ns = now_ns;
            } else {
                self.pending_seq_advance += fwd_dist_usize;
            }

            // 2. Check if PPS EMA update
            let elapsed_ns = now_ns.saturating_sub(self.last_pps_update_time_ns);
            if elapsed_ns >= RX_PPS_UPDATE_INTERVAL_NS {
                let elapsed_secs = elapsed_ns as f64 / 1_000_000_000.0;

                let interval_pps = self.pending_seq_advance as f64 / elapsed_secs;

                self.current_pps_ema = (1.0 - Self::ALPHA_RATE) * self.current_pps_ema
                    + Self::ALPHA_RATE * interval_pps;

                self.last_pps_update_time_ns = now_ns;
                self.pending_seq_advance = 0;
            }

            // 3. Update window
            let start_clear_seq = self.highest_seq.next();
            let jump = cmp::min(fwd_dist_usize, Self::WINDOW_CAPACITY);

            if jump >= Self::WINDOW_CAPACITY {
                self.window.clear_range(0, Self::WINDOW_CAPACITY);
                self.valid_history_len = 1;
            } else {
                // advance + set seqn
                let start_idx = self.seq_to_index(start_clear_seq);
                let end_seq = seq.next();
                let end_idx = self.seq_to_index(end_seq);

                self.window.clear_range(start_idx, end_idx);

                self.valid_history_len = cmp::min(
                    Self::WINDOW_CAPACITY,
                    self.valid_history_len + fwd_dist_usize,
                );
            }

            self.highest_seq = seq;

            let idx = self.seq_to_index(seq);
            self.window.set_range(idx, idx + 1);
        } else if fwd_dist_usize == 0 {
            // duplicate head seqn
            let idx = self.seq_to_index(seq);
            self.window.set_range(idx, idx + 1);
        } else {
            // set seqn
            let back_dist = seq.distance_to(&self.highest_seq);
            if (back_dist as usize) < Self::WINDOW_CAPACITY {
                let idx = self.seq_to_index(seq);
                self.window.set_range(idx, idx + 1);
            }
        }
    }

    pub fn get_plr(&self) -> f64 {
        if self.valid_history_len == 0 {
            return 0.0;
        }

        // 1. get dynamic_window_len
        let pps = self.current_pps_ema.max(1.0);
        let time_based_window = (pps * Self::TARGET_WINDOW_DURATION_SEC).ceil() as usize;
        let dynamic_window_len = time_based_window
            .max(Self::MIN_WINDOW_SAMPLES) // At least 30 samples
            .min(Self::WINDOW_CAPACITY) // Max hardware buffer size
            .min(self.valid_history_len); // Max actual history available

        if dynamic_window_len == 0 {
            return 0.0;
        }

        // 3. Determine Range
        let offset = (dynamic_window_len as SeqNInnerType).wrapping_sub(1);
        let start_seq = self.highest_seq.wrapping_sub(offset);
        let end_seq = self.highest_seq.next();

        let start_idx = self.seq_to_index(start_seq);
        let end_idx = self.seq_to_index(end_seq);

        let received = self.window.count_ones_in_range(start_idx, end_idx) as f64;
        let expected = dynamic_window_len as f64;

        if received >= expected {
            0.0
        } else {
            1.0 - (received / expected)
        }
    }

    pub fn get_pps(&self) -> f64 {
        self.current_pps_ema
    }

    pub fn reset(&mut self) {
        self.initialized = false;
        self.window.clear_range(0, Self::WINDOW_CAPACITY);
        self.valid_history_len = 0;
        self.current_pps_ema = 20.0;
        self.pending_seq_advance = 0;
        self.last_pps_update_time_ns = 0;
    }

    fn initialize(&mut self, now_ns: u64, seq: SequenceNumber) {
        self.initialized = true;
        self.highest_seq = seq;
        self.last_pps_update_time_ns = now_ns;
        self.valid_history_len = 1;
        self.window.clear_range(0, Self::WINDOW_CAPACITY);
        self.pending_seq_advance = 0;

        let idx = self.seq_to_index(seq);
        self.window.set_range(idx, idx + 1);
    }

    #[inline(always)]
    fn seq_to_index(&self, seq: SequenceNumber) -> usize {
        let val: usize = seq.into();
        val % Self::WINDOW_CAPACITY
    }
}
