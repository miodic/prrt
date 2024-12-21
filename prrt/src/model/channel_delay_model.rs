use std::time::Duration;

use crate::constants::OS_DELAY;

pub(crate) struct ChannelDelayModel {
    rtt: Duration,
    update_count: u64,
}

impl Default for ChannelDelayModel {
    fn default() -> Self {
        Self {
            rtt: OS_DELAY,
            update_count: 0,
        }
    }
}

impl ChannelDelayModel {
    pub fn update(&mut self, rtt_sample: u32) {
        self.update_count += 1;
        let rtt_sample = Duration::from_micros(rtt_sample.into());
        if rtt_sample >= self.rtt {
            let diff = rtt_sample - self.rtt;
            self.rtt += diff / self.update_count as u32;
        } else {
            let diff = self.rtt - rtt_sample;
            self.rtt -= diff / self.update_count as u32;
        }
    }

    pub fn rtt(&self) -> Duration {
        self.rtt
    }
}
