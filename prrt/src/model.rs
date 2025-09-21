pub mod application_datarate;
pub mod channel_delay_model;
pub mod channel_loss_average_receiver;
pub mod channel_loss_average_sender;

use channel_delay_model::ChannelRTTAverage;
use channel_loss_average_receiver::ChannelLossAverageModelReceiver;
use channel_loss_average_sender::ChannelLossAverageModelSender;

// Alias models
pub(crate) type ChannelLossModelSender = ChannelLossAverageModelSender;
pub(crate) type ChannelLossModelReceiver = ChannelLossAverageModelReceiver;
pub(crate) type ChannelDelayModel = ChannelRTTAverage;
