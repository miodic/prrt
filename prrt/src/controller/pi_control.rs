pub(crate) struct PIControl {
    // Packet Debt
    proportional_gain: f64,
    integral_gain: f64,
    integral_error: f64,

    // Model Bias
    model_bias_gain: f64,
    model_bias_integral: f64,

    // local channel erasure rate
    channel_erasure_rate_ema: f64,
    last_channel_expected: f64,
    last_channel_received: f64,
    ema_alpha: f64,
}

impl PIControl {
    pub fn new() -> Self {
        Self {
            proportional_gain: 0.0005,
            integral_gain: 0.00001,
            integral_error: 0.0,

            model_bias_gain: 0.005,
            model_bias_integral: 0.0,

            channel_erasure_rate_ema: 0.0,
            last_channel_expected: 0.0,
            last_channel_received: 0.0,
            ema_alpha: 0.6, // fairly aggressive
        }
    }

    pub fn get_corrected_erasure_rate(
        &mut self,
        e2e_erasure_rate: f64,
        target_erasure_rate: f64,
        total_source_packets_sent: u64,
        expected_erasure_rate_mass: f64,
        channel_expected_total: f64,
        channel_received_total: f64,
    ) -> Result<(f64, f64, f64), ()> {
        self.update_local_channel_erasure_rate(channel_expected_total, channel_received_total);
        // Returns (Corrected Rate, Model Error)
        // 1. Define Target and constants
        const TARGET_DEBT: f64 = 0.0;
        const MIN_DEBT: f64 = -2000. + TARGET_DEBT;
        const MAX_DEBT: f64 = 2000. + TARGET_DEBT;
        const MAX_BIAS_LOGIT: f64 = 3.0;

        // 1. Account for model error.
        let expected_erasure_rate: f64 =
            expected_erasure_rate_mass / total_source_packets_sent.max(1) as f64;

        let channel_model_error = e2e_erasure_rate - expected_erasure_rate;

        self.model_bias_integral += channel_model_error;

        let max_integral = MAX_BIAS_LOGIT / self.model_bias_gain;
        self.model_bias_integral = self.model_bias_integral.clamp(-max_integral, max_integral);

        let bias_correction_logit = self.model_bias_gain * self.model_bias_integral;

        // 2. Control based on model debt
        let current_packet_debt =
            total_source_packets_sent as f64 * (e2e_erasure_rate - target_erasure_rate);

        let debt_error = current_packet_debt - TARGET_DEBT;

        self.integral_error += debt_error;

        // decide what to do when integral error exceeds a threshold
        // TODO: define and use "system is controllable"
        //self.integral_error = self.integral_error.max(MIN_DEBT);
        if self.integral_error > MAX_DEBT {
            //println!("INFO: Uncontrollable Warning");
            //return Err(());
        }

        let debt_adjustment_logit: f64 =
            (self.proportional_gain * debt_error) + (self.integral_gain * self.integral_error);

        // 6. Apply
        let clamped_local_rate = self.channel_erasure_rate_ema.clamp(1e-9, 1.0 - 1e-9);
        let local_logit: f64 = (clamped_local_rate / (1.0 - clamped_local_rate)).ln();

        // Summation: Base + Model Bias + Short-term Debt Adjustment
        let new_logit: f64 = local_logit + bias_correction_logit + debt_adjustment_logit;

        let corrected_rate: f64 = 1.0 / (1.0 + (-new_logit).exp());

        Ok((corrected_rate, channel_model_error, current_packet_debt))
    }

    // simple EMA
    fn update_local_channel_erasure_rate(
        &mut self,
        channel_expected_total: f64,
        channel_received_total: f64,
    ) {
        let delta_expected = (channel_expected_total - self.last_channel_expected).max(0.0);
        let delta_received = (channel_received_total - self.last_channel_received).max(0.0);

        self.last_channel_expected = channel_expected_total;
        self.last_channel_received = channel_received_total;

        if delta_expected > 1e-9 {
            let instantaneous_loss = (delta_expected - delta_received).max(0.0) / delta_expected;

            self.channel_erasure_rate_ema = (1.0 - self.ema_alpha) * self.channel_erasure_rate_ema
                + self.ema_alpha * instantaneous_loss;
        }
    }
}
