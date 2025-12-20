use std::time::Duration;

use crate::constants::{RX_MIN_PACKETS, RX_MIN_WINDOW_DURATION_SEC, RX_WINDOW_CAPACITY};

pub(crate) struct PIControl {
    // basis
    long_term_erasure_rate: f64,
    // I
    packet_debt_integral: f64,
    integral_force_min: f64,
    integral_force_max: f64,
    reference_i_saturation: f64,
    // II
    packet_debt_double_integral: f64,
    double_integral_force_min: f64,
    double_integral_force_max: f64,
    double_integral_acc_min: f64,
    double_integral_acc_max: f64,
    computed_double_integral_gain: f64,
}

impl PIControl {
    pub fn new(target_erasure_rate: f64) -> Self {
        // I-Term Constraints
        let i_force_min: f64 = -0.5;
        let i_force_max: f64 = 3.0;

        let ii_force_min: f64 = -0.5;
        let ii_force_max: f64 = 1.0;
        let ii_acc_min: f64 = -50_000.0;
        let ii_acc_max: f64 = 100_000.0;

        let ii_gain: f64 =
            ii_force_max.abs().max(ii_force_min.abs()) / ii_acc_max.abs().max(ii_acc_min.abs());

        // at loss 0.01, we want max I gain at I_SATURATION_BASELINE packet debt.
        const I_SATURATION_BASELINE: f64 = 100.0;

        // Initial estimate is 10x odds of target erasure rate
        let long_term_erasure_rate =
            (10.0 * target_erasure_rate) / (1.0 + 9.0 * target_erasure_rate);

        Self {
            long_term_erasure_rate: long_term_erasure_rate.min(0.95),

            packet_debt_integral: 0.0,
            integral_force_min: i_force_min,
            integral_force_max: i_force_max,
            reference_i_saturation: I_SATURATION_BASELINE,

            packet_debt_double_integral: 0.0,
            double_integral_force_min: ii_force_min,
            double_integral_force_max: ii_force_max,
            double_integral_acc_min: ii_acc_min,
            double_integral_acc_max: ii_acc_max,
            computed_double_integral_gain: ii_gain,
        }
    }

    pub fn update_observer(
        &mut self,
        channel_erasure_rate: f64,
        pps_estimate: f64,
        dt: Duration,
    ) -> f64 {
        let base_alpha = self.long_term_erasure_rate;

        // 1. RX window
        let ideal_packets = pps_estimate * RX_MIN_WINDOW_DURATION_SEC;
        let actual_window_packets = ideal_packets.max(RX_MIN_PACKETS).min(RX_WINDOW_CAPACITY);
        let receiver_window_duration = actual_window_packets / pps_estimate.max(1.0);

        // 2. time coverage
        let dt_secs = dt.as_secs_f64();
        let time_coverage_ratio = dt_secs / receiver_window_duration;

        // 3. confidence
        let effective_dt_for_packets = dt_secs.min(receiver_window_duration);
        let estimated_packets_in_window = pps_estimate * effective_dt_for_packets;
        let packet_confidence_ratio = estimated_packets_in_window / RX_MIN_PACKETS;

        // 4. dynamic alpha based on coverage + confidence
        let combined_mass = time_coverage_ratio * packet_confidence_ratio;
        let mass_adjusted_alpha = base_alpha * combined_mass * 0.95;
        let final_alpha = mass_adjusted_alpha.clamp(1e-10, 0.6);

        // 5. EMA with final_alpha
        self.long_term_erasure_rate = self.long_term_erasure_rate
            + final_alpha * (channel_erasure_rate - self.long_term_erasure_rate);

        self.long_term_erasure_rate
    }

    pub fn compute_control_action(
        &mut self,
        e2e_erasure_rate: f64,
        target_erasure_rate: f64,
        total_source_packets_sent: u64,
    ) -> Result<(f64, f64, f64, f64), ()> {
        let basis_rate = self.long_term_erasure_rate;
        let safe_basis = basis_rate.clamp(1e-10, 0.95);
        let basis_logit = (safe_basis / (1.0 - safe_basis)).ln();

        // 1. Dynamic I gain, higher erasure rates cause much higher debt -> require reduced gain.
        const REF_RATE: f64 = 0.01; // 1% loss is our anchor point
        let saturation_scaler = (basis_rate / REF_RATE).max(0.1);
        let dynamic_saturation = self.reference_i_saturation * saturation_scaler;
        let dynamic_i_gain = self
            .integral_force_max
            .abs()
            .max(self.integral_force_min.abs())
            / dynamic_saturation;

        // 2. Compute I term (Packet Debt)
        const WARMUP_PACKETS: f64 = 500.0;
        let reliability_weight =
            (total_source_packets_sent as f64 / WARMUP_PACKETS).clamp(0.0, 1.0);

        let current_debt =
            total_source_packets_sent as f64 * (e2e_erasure_rate - target_erasure_rate);

        self.packet_debt_integral = current_debt * reliability_weight;

        let i_force = self.packet_debt_integral * dynamic_i_gain;
        let i_force_clamped = i_force.clamp(self.integral_force_min, self.integral_force_max);

        // 3. compute II term (accumulated packet debt)
        self.packet_debt_double_integral += self.packet_debt_integral;

        self.packet_debt_double_integral = self
            .packet_debt_double_integral
            .clamp(self.double_integral_acc_min, self.double_integral_acc_max);

        let ii_force = self.packet_debt_double_integral * self.computed_double_integral_gain;
        let ii_force_clamped = ii_force.clamp(
            self.double_integral_force_min,
            self.double_integral_force_max,
        );

        // 4. Apply correction
        let final_logit = basis_logit + i_force_clamped + ii_force_clamped;

        // 5. convert back to probability (sigmoid)
        let compensated_rate = 1.0 / (1.0 + (-final_logit).exp());
        let safe_rate = compensated_rate.clamp(1e-10, 0.95);

        Ok((
            safe_rate,
            self.packet_debt_integral,
            self.packet_debt_double_integral,
            basis_rate,
        ))
    }
}
