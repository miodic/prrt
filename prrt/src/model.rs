pub mod application_datarate;
pub mod channel_data_rate_model;
pub mod channel_delay_model;
pub mod channel_loss_model;

use channel_data_rate_model::ChannelDataRateModel;
use channel_delay_model::ChannelDelayModel;
use channel_loss_model::ChannelLossModel;

use crate::packet::FeedbackPacket;

pub struct ChannelModel {
    datarate: ChannelDataRateModel,
    loss: ChannelLossModel,
    delay: ChannelDelayModel,
}

impl Default for ChannelModel {
    fn default() -> Self {
        Self {
            datarate: ChannelDataRateModel::default(),
            loss: ChannelLossModel::default(),
            delay: ChannelDelayModel::default(),
        }
    }
}

impl ChannelModel {
    pub fn update_from_feedback(&mut self, feedback: FeedbackPacket, recv_time: u32) {
        self.delay
            .update(recv_time.wrapping_sub(feedback.get_timestamp()));

        self.loss.update(feedback.get_loss_rate());

        println!(
            "INTERNAL MODEL UPDATE: RTT={:?} LOSS={:?}",
            self.delay.rtt(),
            self.loss.plr(),
        );
    }

    pub fn plr(&self) -> f32 {
        self.loss.plr()
    }
}
