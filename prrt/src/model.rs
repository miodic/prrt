pub mod channel_delay_model;

use channel_delay_model::ChannelRTTAverage;

// Alias models
pub(crate) type ChannelDelayModel = ChannelRTTAverage;
