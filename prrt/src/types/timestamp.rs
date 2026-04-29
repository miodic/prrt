use std::ops::{Add, Sub};

use crate::{packet::PacketHeader, types::ProtocolTime};

pub(crate) const TS_BITS: usize = 48;
pub(crate) type TimestampInnerType = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timestamp {
    value: TimestampInnerType,
}

impl PacketHeader<TS_BITS, { TS_BITS.div_ceil(8) }> for Timestamp {
    fn to_be_bytes(&self) -> [u8; TS_BITS.div_ceil(8)] {
        let full_bytes = (self.value & Self::MASK).to_be_bytes();
        full_bytes[full_bytes.len() - Self::BYTES..]
            .try_into()
            .unwrap()
    }

    fn from_be_bytes(words: [u8; TS_BITS.div_ceil(8)]) -> Self {
        let mut padded = [0u8; std::mem::size_of::<TimestampInnerType>()];
        let diff = padded.len() - words.len();
        padded[diff..].copy_from_slice(&words);
        Self {
            value: TimestampInnerType::from_be_bytes(padded) & Self::MASK,
        }
    }
}

impl Timestamp {
    pub const MASK: TimestampInnerType =
        TimestampInnerType::MAX >> (TimestampInnerType::BITS - TS_BITS as u32);

    #[inline(always)]
    pub fn now() -> Self {
        Self::from_raw_micros(ProtocolTime::now())
    }

    #[inline(always)]
    pub fn from_raw_micros(micros: u64) -> Self {
        Self {
            value: micros & Self::MASK,
        }
    }

    #[inline(always)]
    pub fn is_before(&self, other: Self) -> bool {
        let diff = self.value.wrapping_sub(other.value) & Self::MASK;
        diff > (Self::MASK >> 1)
    }

    #[inline(always)]
    pub fn is_after(&self, other: Self) -> bool {
        let diff = other.value.wrapping_sub(self.value) & Self::MASK;
        diff > (Self::MASK >> 1)
    }

    #[inline(always)]
    pub fn forward_difference(&self, other: Self) -> TimestampInnerType {
        other.value.wrapping_sub(self.value) & Self::MASK
    }

    #[inline(always)]
    pub fn micros(&self) -> u64 {
        self.value
    }
}

impl Add<TimestampInnerType> for Timestamp {
    type Output = Timestamp;

    #[inline(always)]
    fn add(self, value: TimestampInnerType) -> Self::Output {
        Timestamp {
            value: self.value.wrapping_add(value & Self::MASK) & Self::MASK,
        }
    }
}

impl Sub<TimestampInnerType> for Timestamp {
    type Output = Timestamp;

    #[inline(always)]
    fn sub(self, value: TimestampInnerType) -> Self::Output {
        Timestamp {
            value: self.value.wrapping_sub(value & Self::MASK) & Self::MASK,
        }
    }
}

impl PartialOrd for Timestamp {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timestamp {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if self.value == other.value {
            std::cmp::Ordering::Equal
        } else if self.is_after(*other) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Less
        }
    }
}
