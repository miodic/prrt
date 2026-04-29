pub(crate) mod channel_delay_model;
pub(crate) mod channel_plr_model;

use channel_delay_model::ChannelRTTAverage;

// Alias models
pub(crate) type ChannelDelayModel = ChannelRTTAverage;
