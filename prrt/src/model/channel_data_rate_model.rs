use core::f64;

pub(crate) struct ChannelDataRateModel {
    rate: f64,
}

impl Default for ChannelDataRateModel {
    fn default() -> Self {
        Self { rate: f64::MAX }
    }
}
