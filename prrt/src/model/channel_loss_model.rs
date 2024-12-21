pub(crate) struct ChannelLossModel {
    plr: f32,
}

impl Default for ChannelLossModel {
    fn default() -> Self {
        Self { plr: 0. }
    }
}

impl ChannelLossModel {
    pub fn plr(&self) -> f32 {
        self.plr
    }

    pub fn update(&mut self, plr: f32) {
        self.plr = plr;
    }
}
