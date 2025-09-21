use crate::model::channel_loss_average_receiver::PaketLossRate;

/// ChannelLossAverageModelSender
/// i.i.d. bayesian process with erasure proability `plr`.
pub(crate) struct ChannelLossAverageModelSender {
    plr: f32,
}

impl Default for ChannelLossAverageModelSender {
    fn default() -> Self {
        Self { plr: 0.0 }
    }
}

impl ChannelLossAverageModelSender {
    /// Returns the current running average
    pub fn plr(&self) -> f32 {
        self.plr
    }

    /// Set new value
    pub fn update(&mut self, plr: PaketLossRate) {
        self.plr = plr.value;
    }
}
