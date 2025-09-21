use crate::{packet::PacketHeader, types::SequenceNumber};

/// ChannelLossAverageModelReceiver
/// Simplified and highly performant loss model that computes plr as a running average.
/// pure & optimized i.i.d. bayesian process assumption
/// computes average over entire history.
/// TODO: u64 overflow protection
pub(crate) struct ChannelLossAverageModelReceiver {
    total_packets: u64,
    lost_packets: u64,
}

impl Default for ChannelLossAverageModelReceiver {
    fn default() -> Self {
        Self {
            total_packets: 1,
            lost_packets: 0,
        }
    }
}

impl ChannelLossAverageModelReceiver {
    /// Get the current running average
    #[inline(always)]
    pub fn plr(&self) -> PaketLossRate {
        ((self.lost_packets as f32) / (self.total_packets as f32)).into()
    }

    /// Mark SequenceNumber lost in the binary loss sequence
    /// i.i.d. bayesian process optimization: ignore _seq and compute plr as running average.
    #[inline(always)]
    pub fn loss(&mut self, _seq: SequenceNumber) {
        self.total_packets += 1;
        self.lost_packets += 1;
    }

    /// Mark SequenceNumber received in the binary loss sequence
    /// i.i.d. bayesian process optimization: ignore _seq and compute plr as running average.
    #[inline(always)]
    pub fn recv(&mut self, _seq: SequenceNumber) {
        self.total_packets += 1;
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PaketLossRate {
    pub value: f32,
}

impl From<f32> for PaketLossRate {
    fn from(value: f32) -> Self {
        Self { value }
    }
}

impl PacketHeader<32, 4> for PaketLossRate {
    fn to_be_bytes(&self) -> [u8; 4] {
        self.value.to_be_bytes()
    }

    fn from_be_bytes(words: [u8; 4]) -> Self {
        f32::from_be_bytes(words).into()
    }
}
