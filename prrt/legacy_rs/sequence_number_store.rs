use std::ops::RangeInclusive;

use crate::types::{SequenceNumber, WrappingBitArray};

/// Optimized implementation of a SequenceNumberStore for <=24 bit SequenceNumbers.
/// It can work for larger SequenceNumbers but the memory footprint becomes noticable.
///
/// Speed is constant time for all operations due to limited input ranges from underlying code block size 255 for GF(2^8).
/// We create a bitmap that holds the entire sequence number space.
/// we keep track of min and max values which represent the currently active window.
/// We can count the number of missing packets in ~7=4+3+2 instructions by summing popcnt over up to four u64 = 256 bits with 2 masks.
/// We can insert a range in ~8 instructions over four u64 = 256 bit.
/// Furthermore, since we use an explicit start and end cursors, we can easily make use of the entire bit range.

/// SequenceNumberStore
///
/// If start==end, the range is empty.
#[derive(Debug)]
pub struct SequenceNumberStore {
    store: WrappingBitArray<Inner, STORE_INNER_COUNT>,
    start: SequenceNumber, // oldest active SequenceNumber
    end: SequenceNumber,   // points to newest+1 SequenceNumber
}

impl Default for SequenceNumberStore {
    fn default() -> Self {
        Self {
            store: WrappingBitArray::new(),
            start: 0.into(),
            end: 0.into(),
        }
    }
}

impl SequenceNumberStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a new sequencenumber into the store.
    ///
    /// if seq between end and start, advance start to seq, clearing all bits between start, seq
    pub fn insert(&mut self, seq: SequenceNumber) {
        if self.in_window(seq) {
            // dont advance start, its inside the range.
            self.store.set(seq.into());
        } else {
            // 1. set seq
            self.store.set(seq.into());
            // 2. update end
            self.end = seq.wrapping_add(1);
        }
    }

    /// Prune all sequence numbers inside [start, cutoff).
    ///
    /// Cuttoff will be retained.
    ///
    /// This should be used on packet delivery.
    pub fn prune(&mut self, cutoff: SequenceNumber) {
        if self.in_window(cutoff) {
            self.store.clear_range(self.start.into(), cutoff.into());
            self.start = cutoff;
        }
    }

    /// Checks whenever a sequence number is present in the store.
    pub fn contains(&self, seq: SequenceNumber) -> bool {
        if self.in_window(seq) {
            self.store.get(seq.into())
        } else {
            false
        }
    }

    fn in_window(&self, seq: SequenceNumber) -> bool {
        let distance_to_target = self.start.forward_distance_to(seq);
        let distance_to_end = self.start.forward_distance_to(self.end);
        distance_to_target < distance_to_end
    }
}

/*

impl SequenceNumberStore {
    pub fn insert(&mut self, seq: SequenceNumber) {
        self.insert_range(seq..=seq);
    }

    /// Insert the range into the SequenceNumberStore.
    ///
    /// We need to do three things.
    /// 1. determine start of the range, which a predecessor can extend
    /// 2. determine end of the range, which a successor can extend
    /// 3. merge overlapping and adjecent ranges
    pub fn insert_range(&mut self, range: RangeInclusive<SequenceNumber>) {
        self.clear_and_set_range(self.end.next(), &range);
        self.end = self.end.max(*range.end());
    }

    pub fn contains(&self, seq: SequenceNumber) -> bool {
        let inside = Self::in_window(self.start, self.end, seq) as u64;

        let idx = seq.inner() as usize;
        let word_idx = idx / INNER_BITS;
        let bit_shift = idx % INNER_BITS;

        let bit = (self.store[word_idx] >> bit_shift) & 1;
        (bit & inside) != 0
    }

    /// Counts the number of sequence numbers in the range \[start, end\], but only within the active window defined by \[self.start, self.end\].
    pub fn count_ones(&self, start: SequenceNumber, end: SequenceNumber) -> usize {
        // --------------------------------------------------------------------
        // 1. clip the user range to the store window, stop early if empty
        // --------------------------------------------------------------------
        let overlap_start = if Self::in_window(self.start, self.end, start) {
            start
        } else {
            self.start
        };
        let overlap_end = if Self::in_window(self.start, self.end, end) {
            end
        } else {
            self.end
        };
        if !Self::in_window(self.start, self.end, overlap_start)
            || !Self::in_window(self.start, self.end, overlap_end)
        {
            return 0;
        }

        // --------------------------------------------------------------------
        // 2. translate to flat bit indices
        // --------------------------------------------------------------------
        let s_idx = overlap_start.inner() as usize;
        let e_idx = overlap_end.inner() as usize;
        let bits = self.store.len() * INNER_BITS; // total bits in bitmap

        // --------------------------------------------------------------------
        // 3. count in one (linear) or two (wrapped) pieces
        // --------------------------------------------------------------------
        let mut total = 0;

        let count_range = |a: usize, b: usize, store: &Box<[u64; STORE_INNER_COUNT]>| -> usize {
            debug_assert!(a <= b);
            let mut acc = 0;

            let a_word = a / INNER_BITS;
            let b_word = b / INNER_BITS;

            if a_word == b_word {
                // both indices in the same 64-bit word
                let mask = Self::word_mask(a % INNER_BITS, b % INNER_BITS);
                return (store[a_word] & mask).count_ones() as usize;
            }

            // first (partial) word
            let first_mask = Self::word_mask(a % INNER_BITS, INNER_BITS - 1);
            acc += (store[a_word] & first_mask).count_ones() as usize;

            // full words between
            for w in (a_word + 1)..b_word {
                acc += store[w].count_ones() as usize;
            }

            // last (partial) word
            let last_mask = Self::word_mask(0, b % INNER_BITS);
            acc += (store[b_word] & last_mask).count_ones() as usize;

            acc
        };

        if s_idx <= e_idx {
            // no wrap
            total = count_range(s_idx, e_idx, &self.store);
        } else {
            // wrapped: tail + head
            total += count_range(s_idx, bits - 1, &self.store);
            total += count_range(0, e_idx, &self.store);
        }

        total
    }

    /// Prune all ranges that have end < SequenceNumber, the start of the lowest remaining range should be set to threshold.
    /// TODO: start should never overtake end, if start is set to a number higher than end, set end to start.
    /// This should be based on a forward distance between start and end that works over wrapping of the sequence numberts.
    pub fn prune(&mut self, threshold: SequenceNumber) {
        // Nothing to do if we are already past `threshold`.
        if Self::in_window(self.start, self.end, threshold) && threshold != self.start {
            self.start = threshold;

            if !Self::in_window(self.start, self.end, self.end) {
                self.end = self.start;
            }
        }
    }

    /// Clears bits between `start` and `range.end()` that are NOT in `range`,
    /// then sets all bits within `range`. Operates efficiently on 64-bit words.
    ///
    /// If `start > range.end()`, only sets bits in `range`.
    pub fn clear_and_set_range(
        &mut self,
        start: SequenceNumber,
        range: &RangeInclusive<SequenceNumber>,
    ) {
        let start_idx = start.inner() as usize;
        let r_start = range.start().inner() as usize;
        let r_end = range.end().inner() as usize;

        // Determine which 64-bit words need modification
        let (first_word, last_word) = if start_idx <= r_end {
            // Need to clear: touch word containing `start` through word containing `r_end`
            (start_idx / INNER_BITS, r_end / INNER_BITS)
        } else {
            // No clearing needed: only touch words containing the new range
            (r_start / INNER_BITS, r_end / INNER_BITS)
        };

        // Process each affected 64-bit word
        for word_idx in first_word..=last_word {
            let word_base = word_idx * INNER_BITS;
            let word_end = word_base + INNER_BITS - 1;

            // Create clear mask: 1s for bits to clear between start and r_end (excluding range)
            let clear_mask = if start_idx <= r_end && word_end >= start_idx && word_base <= r_end {
                let clr_lo = start_idx.max(word_base) - word_base;
                let clr_hi = r_end.min(word_end) - word_base;
                Self::word_mask(clr_lo, clr_hi)
            } else {
                0
            };

            // Create set mask: 1s for bits to set within range
            let set_mask = if r_start <= word_end && r_end >= word_base {
                let set_lo = r_start.max(word_base) - word_base;
                let set_hi = r_end.min(word_end) - word_base;
                Self::word_mask(set_lo, set_hi)
            } else {
                0
            };

            // Apply: clear unwanted bits, then set range bits
            self.store[word_idx] = (self.store[word_idx] & !clear_mask) | set_mask;
        }
    }

    /// Creates a 64-bit mask with 1s in bit positions [lo, hi] inclusive.
    ///
    /// Examples:
    /// - `word_mask(0, 2)` → `0b111` (bits 0,1,2 set)
    /// - `word_mask(2, 4)` → `0b11100` (bits 2,3,4 set)
    #[inline(always)]
    const fn word_mask(lo: usize, hi: usize) -> u64 {
        debug_assert!(lo <= hi && hi < 64);

        let len = hi - lo + 1; // 1 ≤ len ≤ 64
        let ones = u64::MAX >> ((64 - len) & 63);
        ones << lo // move the block to its slot
    }

    #[inline(always)]
    fn in_window(start: SequenceNumber, end: SequenceNumber, target: SequenceNumber) -> bool {
        let mask = SequenceNumber::MASK;
        let d_target = target.inner().wrapping_sub(start.inner()) & mask;
        let d_end = end.inner().wrapping_sub(start.inner()) & mask;
        d_target <= d_end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_sequence_number_store() {
        let mut store = SequenceNumberStore::default();
        store.insert_range(0.into()..=2.into());
        println!("{:64b}", store.store[0]);
        assert_eq!(store.store[0], 0b000111);
        store.insert_range(4.into()..=5.into());
        println!("{:64b}", store.store[0]);
        assert_eq!(store.store[0], 0b110111);
        store.insert_range(3.into()..=3.into());
        println!("{:64b}", store.store[0]);
        assert_eq!(store.store[0], 0b111111)
    }

    #[test]
    fn test_store_size_overflow() {
        let mut store = SequenceNumberStore::default();
        store.insert_range(0.into()..=SequenceNumber::MAX);
    }

    #[test]
    fn test_sequence_number_store_use1() {
        let mut store = SequenceNumberStore::default();
        store.insert_range(0.into()..=2.into());
        assert_eq!(store.store[0], 0b000111);
        store.insert_range(4.into()..=5.into());
        assert_eq!(store.store[0], 0b110111);
        store.insert_range(7.into()..=254.into());

        for i in (0..=2).chain(4..=5).chain(7..=254) {
            assert!(store.contains(i.into()));
        }

        for i in [3, 6, 255] {
            assert!(!store.contains(i.into()));
        }

        assert_eq!(store.count_ones(0.into(), 255.into()), 256 - 3);
        store.prune(250.into());
        assert_eq!(store.count_ones(0.into(), 255.into()), 4);
        assert_eq!(store.count_ones(251.into(), 254.into()), 4);
        for i in 251..=254 {
            assert!(store.contains(i.into()));
        }
        for i in (0..=250).chain(255..=255) {
            assert!(!store.contains(i.into()));
        }
        store.insert(5.into());
        assert!(store.contains(5.into()));
        for i in (251..=254).chain(5..=5) {
            assert!(store.contains(i.into()));
        }
        store.insert(0.into());
        for i in (251..=254).chain(5..=5).chain(0..=0) {
            assert!(store.contains(i.into()));
        }
        assert_eq!(store.count_ones(0.into(), 255.into()), 6);
        assert_eq!(store.count_ones(0.into(), 5.into()), 2);
        assert_eq!(store.count_ones(0.into(), 100.into()), 2);
        assert_eq!(store.count_ones(253.into(), 5.into()), 4);
    }

    #[test]
    fn test_clear_wrapped_window() {
        let mut store = SequenceNumberStore::default();
        // Fill the entire space, this is valid.
        store.insert_range(0.into()..=SequenceNumber::MAX);
        // store.start = 0, store.end = SequenceNumber::MAX
        // inserting more bit ranges will ignore start, and only set the specified range.
        // if bits between 0..=5 were not yet set, this will set them.
        //store.clear_and_set_range(SequenceNumber::MAX.prev(), &(0.into()..=5.into()));
        store.insert_range(0.into()..=5.into());
        assert_eq!(
            store.count_ones(0.into(), SequenceNumber::MAX),
            SequenceNumber::MASK as usize + 1
        );
    }
}
 */
