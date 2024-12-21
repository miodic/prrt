use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub enum ApplicationDatarateModel {
    Bounded(SourceDataRateModel),
    UnBounded(LosslessSourceDataRateModel),
}

pub trait DataRateModel {
    fn insert_packet(&mut self, length: u32, source_time: Instant);
    fn bitrate(&mut self) -> f64;
}

#[derive(Debug)]
pub struct LosslessSourceDataRateModel {}

impl DataRateModel for LosslessSourceDataRateModel {
    fn insert_packet(&mut self, _length: u32, _source_time: Instant) {}

    fn bitrate(&mut self) -> f64 {
        0.
    }
}
#[derive(Debug)]
pub struct SourceDataRateModelPacket {
    rate: f64,
    deadline: Instant,
}
#[derive(Debug)]
pub struct SourceDataRateModel {
    packets: BTreeMap<Instant, SourceDataRateModelPacket>,
    current_total_bitrate: f64,
    last_cleanup: Instant,
    duration: Duration,
}

impl SourceDataRateModel {
    pub fn new(target_delay: Duration) -> Self {
        Self {
            packets: BTreeMap::new(),
            current_total_bitrate: 0.,
            last_cleanup: Instant::now(),
            duration: target_delay,
        }
    }
}

impl DataRateModel for SourceDataRateModel {
    fn insert_packet(&mut self, length: u32, source_time: Instant) {
        let rate: f64 = length as f64 / self.duration.as_secs_f64();
        let deadline = source_time + self.duration;

        match self.packets.entry(deadline) {
            std::collections::btree_map::Entry::Vacant(vacant_entry) => {
                vacant_entry.insert(SourceDataRateModelPacket { rate, deadline });
            }
            std::collections::btree_map::Entry::Occupied(mut occupied_entry) => {
                // This is extremely unlikely.
                occupied_entry.get_mut().rate += rate;
            }
        }

        self.current_total_bitrate += rate;
    }

    fn bitrate(&mut self) -> f64 {
        let now = Instant::now();
        self.last_cleanup = now;

        // remove expired packets.
        // Maybe optimize by not iteratig but cutting out a subtree
        //  This opt. is good if |reads| << |writes| TODO: figure out if this is the case.
        while let Some(entry) = self.packets.first_entry() {
            if &now >= entry.key() {
                self.current_total_bitrate -= entry.remove().rate;
            } else {
                break;
            }
        }

        self.current_total_bitrate
    }
}
