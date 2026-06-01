use core::cmp::Ordering;

use crate::packet::PacketHeader;

#[cfg(any(
    all(feature = "seq8", feature = "seq16"),
    all(feature = "seq8", feature = "seq24"),
    all(feature = "seq8", feature = "seq32"),
    all(feature = "seq8", feature = "seq40"),
    all(feature = "seq16", feature = "seq24"),
    all(feature = "seq16", feature = "seq32"),
    all(feature = "seq16", feature = "seq40"),
    all(feature = "seq24", feature = "seq32"),
    all(feature = "seq24", feature = "seq40"),
    all(feature = "seq32", feature = "seq40"),
))]
compile_error!("Multiple sequence number bit-widths enabled! You must select exactly one seq feature.");
#[cfg(not(any(
    feature = "seq8",
    feature = "seq16",
    feature = "seq24",
    feature = "seq32",
    feature = "seq40"
)))]
compile_error!("No sequence number bit-width enabled! You must select exactly one seq feature.");

#[cfg(feature = "seq8")]
pub const SEQUENCE_NUMBER_BITS: usize = 8;
#[cfg(feature = "seq16")]
pub const SEQUENCE_NUMBER_BITS: usize = 16;
#[cfg(feature = "seq24")]
pub const SEQUENCE_NUMBER_BITS: usize = 24;
#[cfg(feature = "seq32")]
pub const SEQUENCE_NUMBER_BITS: usize = 32;
#[cfg(feature = "seq40")]
pub const SEQUENCE_NUMBER_BITS: usize = 40;
//#[cfg(feature = "seq20")]
//pub const SEQUENCE_NUMBER_BITS: usize = 20;


// Widths from 1-8 should use `u8` as the inner type
#[cfg(feature = "seq8")]
pub type SeqNInnerType = u8;

// Widths from 9-16 should use `u16` as the inner type
#[cfg(feature = "seq16")]
pub type SeqNInnerType = u16;

// Widths from 17-32 should use `u32` as the inner type
#[cfg(any(feature = "seq24", feature = "seq32"))]
pub type SeqNInnerType = u32;

// Widths from 33-64 should use `u64` as the inner type
// We cast Sequence Numbers to usize for addressing, usize type for 32 bit systems is u32.
// Thus u64 inner type for SequenceNumber is not supported on 32 bit systems.
#[cfg(all(feature = "seq40", target_pointer_width = "64"))]
pub type SeqNInnerType = u64;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SequenceNumber(SeqNInnerType);

impl PacketHeader<SEQUENCE_NUMBER_BITS, { SEQUENCE_NUMBER_BITS.div_ceil(8) }> for SequenceNumber {
    fn to_be_bytes(&self) -> [u8; Self::BYTES] {
        let full_bytes = (self.0 & SequenceNumber::MASK).to_be_bytes();
        let ret: [u8; Self::BYTES] = full_bytes[full_bytes.len() - Self::BYTES..]
            .try_into()
            .unwrap();
        ret
    }

    fn from_be_bytes(words: [u8; Self::BYTES]) -> Self {
        let mut padded = [0u8; core::mem::size_of::<SeqNInnerType>()];
        let offset = padded.len() - words.len();
        padded[offset..].copy_from_slice(&words);

        let seq = SeqNInnerType::from_be_bytes(padded);

        Self(seq)
    }
}

impl SequenceNumber {
    pub const MAX: SequenceNumber = SequenceNumber(Self::MASK);

    pub const MASK: SeqNInnerType = (1 << SEQUENCE_NUMBER_BITS) - 1;
    pub const HALF_SPACE: SeqNInnerType = 1 << (SEQUENCE_NUMBER_BITS - 1);

    /// Apply mask to ensure we only use SEQUENCE_NUMBER_BITS number of bits
    pub fn mask(value: SeqNInnerType) -> SeqNInnerType {
        value & Self::MASK
    }

    /// Create a new sequence number, applying the bit mask
    pub fn new(value: SeqNInnerType) -> Self {
        Self(Self::mask(value))
    }

    /// Get the inner value as the backing type
    pub fn inner(&self) -> SeqNInnerType {
        self.0
    }

    /// Add with wrapping, respecting the bit limit
    pub fn wrapping_add(&self, rhs: SeqNInnerType) -> Self {
        Self::new(self.0.wrapping_add(rhs))
    }

    /// Subtract with wrapping, respecting the bit limit
    pub fn wrapping_sub(&self, rhs: SeqNInnerType) -> Self {
        Self::new(self.0.wrapping_sub(rhs))
    }

    /// Increment this sequence number in place
    pub fn increment(&mut self) {
        *self = self.wrapping_add(1);
    }

    /// Get the next sequence number (with wrapping)
    pub fn next(&self) -> Self {
        self.wrapping_add(1)
    }

    /// Get the previous sequence number (with wrapping)
    pub fn prev(&self) -> Self {
        self.wrapping_sub(1)
    }

    /// Compute forward distance from self to other.
    pub fn forward_distance_to(&self, other: Self) -> SeqNInnerType {
        other.wrapping_sub(self.inner()).inner()
    }

    /// Calculate the distance from self to other, considering wrapping
    pub fn distance_to(&self, other: &Self) -> SeqNInnerType {
        let self_val = self.0 as u64;
        let other_val = other.0 as u64;
        let max = Self::MASK as u64;
        if self_val <= other_val {
            (other_val - self_val) as SeqNInnerType
        } else {
            ((max - self_val) + other_val + 1) as SeqNInnerType
        }
    }
}

// From backing type to SequenceNumber (this is allowed because we own SequenceNumber)
impl From<SeqNInnerType> for SequenceNumber {
    fn from(value: SeqNInnerType) -> Self {
        Self::new(value)
    }
}

impl From<SequenceNumber> for usize {
    /// Allow conversions from SequenceNumber to usize for indexing.
    /// TODO: guarantee SEQUENCE_NUMBER_BITS < usize::MAX for 32 and 64 bit archs.
    fn from(val: SequenceNumber) -> Self {
        val.0 as usize
    }
}

// Display implementation
impl core::fmt::Display for SequenceNumber {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

// Ordering implementations that handle circular sequence number comparison
impl PartialOrd for SequenceNumber {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SequenceNumber {
    fn cmp(&self, other: &Self) -> Ordering {
        let diff = self.0.wrapping_sub(other.0);
        let half_space = Self::HALF_SPACE;
        if diff == 0 {
            Ordering::Equal
        } else if diff < half_space {
            Ordering::Greater
        } else {
            Ordering::Less
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn test_seq_wrapping_add_edge_cases() {
        let s = SequenceNumber::MAX;
        assert_eq!(s, SequenceNumber((1 << 24) - 1));
        let s = s.next();
        assert_eq!(s, SequenceNumber(0));
        let s = s.prev();
        assert_eq!(s, SequenceNumber((1 << 24) - 1));
    }

    #[test]
    fn test_seq_wrapping_binary_search() {
        let shift = 1;
        let range = 16;

        let v: Vec<SequenceNumber> = (0..range)
            .map(|v| SequenceNumber::from(v).wrapping_sub(shift))
            .collect();
        // We want to find the predecessor to 0, which should be SequenceNumber::MAX
        for i in 0..range {
            let target = SequenceNumber::from(i).wrapping_sub(shift);
            let pos = v.binary_search(&target);
            match pos {
                Ok(p) => assert_eq!(p, i as usize),
                Err(e) => panic!("target={}, err={}", target, e),
            }
        }
    }
}
