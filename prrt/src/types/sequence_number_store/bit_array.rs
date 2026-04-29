use std::ops::{Deref, DerefMut};

/// WrappingBitArray
///
/// TODO: YOU MUST DEFINE LEN RELATIVE TO usize::BITS!!!! i really want const generic expressions feature to be merged, this is so annoying.
/// Note that LEN represents the number of inner elements, not total bits within this array.
#[derive(Debug)]
pub struct WrappingBitArray<const LEN: usize>(pub BitArray<LEN>);

impl<const LEN: usize> Default for WrappingBitArray<LEN> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const LEN: usize> Deref for WrappingBitArray<LEN> {
    type Target = BitArray<LEN>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<const LEN: usize> DerefMut for WrappingBitArray<LEN> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<const LEN: usize> WrappingBitArray<LEN> {
    pub const BITS: usize = BitArray::<LEN>::BITS;

    #[inline]
    pub fn new() -> Self {
        Self(BitArray::new())
    }

    pub fn set_range(&mut self, start: usize, end: usize) {
        debug_assert!(
            start < Self::BITS && end <= Self::BITS,
            "range index out of bounds: `set_range` in WrappingBitArray"
        );

        if start <= end {
            self.0.set_range(start, end);
        } else {
            self.0.set_range(start, Self::BITS);
            self.0.set_range(0, end);
        }
    }

    pub fn clear_range(&mut self, start: usize, end: usize) {
        debug_assert!(
            start < Self::BITS && end <= Self::BITS,
            "range index out of bounds: `clear_range` in WrappingBitArray"
        );

        if start <= end {
            self.0.clear_range(start, end);
        } else {
            self.0.clear_range(start, Self::BITS);
            self.0.clear_range(0, end);
        }
    }

    pub fn count_ones_in_range(&self, start: usize, end: usize) -> u32 {
        debug_assert!(
            start < Self::BITS && end <= Self::BITS,
            "range index out of bounds: `count_ones_in_range` in WrappingBitArray"
        );

        if start <= end {
            self.0.count_ones_in_range(start, end)
        } else {
            self.0.count_ones_in_range(start, Self::BITS) + self.0.count_ones_in_range(0, end)
        }
    }
}

/// Inner types must implement this.
trait BitOperations {
    fn get_bit(self, idx: usize) -> bool;
    fn set_bit(&mut self, idx: usize);
    fn clear_bit(&mut self, idx: usize);

    fn mask_range(start_j: usize, end_j: usize) -> usize;
    fn mask_leading(start_j: usize) -> usize;
    fn mask_trailing(end_j: usize) -> usize;

    // non-self functions
    #[inline(always)]
    fn bit_mask(idx: usize) -> usize {
        1 << idx
    }
}

impl BitOperations for usize {
    #[inline(always)]
    fn get_bit(self, idx: usize) -> bool {
        (self >> idx) & 1 != 0
    }

    #[inline(always)]
    fn set_bit(&mut self, idx: usize) {
        *self |= Self::bit_mask(idx);
    }

    #[inline(always)]
    fn clear_bit(&mut self, idx: usize) {
        *self &= !Self::bit_mask(idx);
    }

    #[inline(always)]
    fn mask_range(start: usize, end: usize) -> usize {
        Self::mask_leading(start) & Self::mask_trailing(end)
    }
    #[inline(always)]
    fn mask_trailing(len: usize) -> usize {
        !(Self::mask_leading(len))
    }
    #[inline(always)]
    fn mask_leading(len: usize) -> usize {
        Self::MAX << len
    }
}

/// BitArray
///
/// TODO: YOU MUST DEFINE LEN RELATIVE TO usize::BITS!!!! i really want const generic expressions feature to be merged, this is so annoying.
/// Note that LEN represents the number of inner elements, not total bits within this array.
#[derive(Debug)]
#[repr(align(64))]
pub struct BitArray<const LEN: usize> {
    pub arr: Box<[usize; LEN]>,
}

impl<const LEN: usize> Default for BitArray<LEN> {
    fn default() -> Self {
        Self {
            arr: Box::new([0usize; LEN]),
        }
    }
}

impl<const LEN: usize> BitArray<LEN> {
    const BITS: usize = LEN * usize::BITS as usize;

    pub fn new() -> Self {
        Self::default()
    }

    #[inline(always)]
    const fn index(bit: usize) -> (usize, usize) {
        let i = bit / usize::BITS as usize;
        let j = bit % usize::BITS as usize;
        (i, j)
    }

    #[inline(always)]
    pub fn get(&self, bit: usize) -> bool {
        debug_assert!(bit < Self::BITS, "index out of bounds: `get` in BitArray");
        let (i, j) = Self::index(bit);
        self.arr[i].get_bit(j)
    }

    #[inline(always)]
    pub fn set(&mut self, bit: usize) {
        debug_assert!(bit < Self::BITS, "index out of bounds: `set` in BitArray");
        let (i, j) = Self::index(bit);
        self.arr[i].set_bit(j);
    }

    #[inline(always)]
    pub fn clear(&mut self, bit: usize) {
        debug_assert!(bit < Self::BITS, "index out of bounds: `clear` in BitArray");
        let (i, j) = Self::index(bit);
        self.arr[i].clear_bit(j);
    }

    pub fn set_range(&mut self, start: usize, end: usize) {
        debug_assert!(
            start <= end && end <= Self::BITS && start < Self::BITS,
            "range index out of bounds: `set_range` in BitArray"
        );

        let (start_i, start_j) = Self::index(start);
        let (end_i, end_j) = Self::index(end);

        if start_i == end_i {
            // single inner
            self.arr[start_i] |= usize::mask_range(start_j, end_j);
        } else {
            // leading partial
            self.arr[start_i] |= usize::mask_leading(start_j);
            // dense (limited vectorization benefit with end-start <= 255)
            self.arr[start_i + 1..end_i].fill(usize::MAX);

            // trailing partial
            if end_j != 0 {
                self.arr[end_i] |= usize::mask_trailing(end_j);
            }
        }
    }

    pub fn clear_range(&mut self, start: usize, end: usize) {
        debug_assert!(
            start <= end && end <= Self::BITS && start < Self::BITS,
            "range index out of bounds: `clear_range` in BitArray"
        );

        let (start_i, start_j) = Self::index(start);
        let (end_i, end_j) = Self::index(end);

        if start_i == end_i {
            // single inner
            self.arr[start_i] &= !usize::mask_range(start_j, end_j);
        } else {
            // leading partial
            self.arr[start_i] &= !usize::mask_leading(start_j);
            // dense (limited vectorization benefit with end-start <= 255)
            self.arr[start_i + 1..end_i].fill(0);
            // trailing partial
            if end_j != 0 {
                self.arr[end_i] &= !usize::mask_trailing(end_j);
            }
        }
    }

    pub fn count_ones_in_range(&self, start: usize, end: usize) -> u32 {
        debug_assert!(
            start <= end && end <= Self::BITS && start < Self::BITS,
            "range index out of bounds: `count_ones_in_range` in BitArray"
        );

        let (start_i, start_j) = Self::index(start);
        let (end_i, end_j) = Self::index(end);

        if start_i == end_i {
            // single inner
            (self.arr[start_i] & usize::mask_range(start_j, end_j)).count_ones()
        } else {
            // leading partial
            let mut count = (self.arr[start_i] & usize::mask_leading(start_j)).count_ones();
            // dense
            for inner in &self.arr[start_i + 1..end_i] {
                count += inner.count_ones();
            }
            // trailing partial
            if end_j != 0 {
                count += (self.arr[end_i] & usize::mask_trailing(end_j)).count_ones();
            }
            count
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, rng};
    use std::ops::Range;

    /// Helper tp generate some random inclusive ranges.
    pub fn random_ranges(n: usize, min: usize, max: usize) -> Vec<Range<usize>> {
        assert!(
            min <= max,
            "`min` must be < `max` to create exclusive ranges"
        );

        let mut rng = rng();
        (0..n)
            .map(|_| {
                // Choose `start` in [min, max-1] so there is always room for `end`.
                let start = rng.random_range(min..=max);

                // Choose `end` in (start, max]  =>  start + 1 ..= max
                // This guarantees `start < end`.
                let end = rng.random_range(start..=max);

                start..end // exclusive range
            })
            .collect()
    }

    #[test]
    fn test_set_range() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }

        let samples = random_ranges(10_000, 0, OUTER_BITS - 1);

        for sample in samples {
            let start = sample.start;
            let end = sample.end;
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            bit_array.set_range(start, end);
            for j in 0..start {
                assert_eq!(bit_array.get(j), false);
            }
            for j in start..end {
                assert_eq!(bit_array.get(j), true);
            }
            for j in end..OUTER_BITS {
                assert_eq!(bit_array.get(j), false);
            }
        }
    }

    #[test]
    fn test_set_clear_range() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }

        let samples = random_ranges(10_000, 0, OUTER_BITS - 1);

        for sample in samples {
            let start = sample.start;
            let end = sample.end;
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            bit_array.set_range(start, end);
            for j in 0..start {
                assert_eq!(bit_array.get(j), false);
            }
            for j in start..end {
                assert_eq!(bit_array.get(j), true);
            }
            for j in end..OUTER_BITS {
                assert_eq!(bit_array.get(j), false);
            }
            bit_array.clear_range(start, end);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), false);
            }
        }
    }

    #[test]
    fn test_set_range_min_edge() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.set_range(0, 0);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
    }

    #[test]
    fn test_clear_range_min_edge() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.clear_range(0, 0);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.set(0);
        assert_eq!(bit_array.get(0), true);
        for i in 1..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.clear_range(0, 1);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
    }

    #[test]
    fn test_set_range_max_edge() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.set_range(OUTER_BITS - 1, OUTER_BITS - 1);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
    }

    #[test]
    fn test_clear_range_max_edge() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.clear_range(OUTER_BITS - 1, OUTER_BITS - 1);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.set(OUTER_BITS - 1);
        assert_eq!(bit_array.get(OUTER_BITS - 1), true);
        for i in 0..OUTER_BITS - 1 {
            assert_eq!(bit_array.get(i), false);
        }
        bit_array.clear_range(OUTER_BITS - 1, OUTER_BITS);
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
    }

    #[test]
    fn test_set_range_0_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        for i in 0..OUTER_BITS {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            bit_array.set_range(i, i);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), false);
            }
        }
    }

    #[test]
    fn test_clear_range_0_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for j in 0..OUTER_BITS {
            bit_array.set(j);
            assert_eq!(bit_array.get(j), true);
        }
        for i in 0..OUTER_BITS {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            for j in 0..OUTER_BITS {
                bit_array.set(j);
                assert_eq!(bit_array.get(j), true);
            }
            bit_array.clear_range(i, i);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), true);
            }
        }
    }

    #[test]
    fn test_set_range_1_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let bit_array: BitArray<INNER_BITS> = BitArray::new();

        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }
        for i in 0..OUTER_BITS {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            bit_array.set_range(i, i + 1);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), i == j);
            }
        }
    }

    #[test]
    fn test_clear_range_1_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();

        for j in 0..OUTER_BITS {
            bit_array.set(j);
            assert_eq!(bit_array.get(j), true);
        }
        for i in 0..OUTER_BITS {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            for j in 0..OUTER_BITS {
                bit_array.set(j);
                assert_eq!(bit_array.get(j), true);
            }
            bit_array.clear_range(i, i + 1);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), i != j);
            }
        }
    }

    #[test]
    fn test_set_range_2_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let bit_array: BitArray<INNER_BITS> = BitArray::new();
        for i in 0..OUTER_BITS {
            assert_eq!(bit_array.get(i), false);
        }

        for i in 0..OUTER_BITS - 1 {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            bit_array.set_range(i, i + 2);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), j == i || j == i + 1);
            }
        }
    }

    #[test]
    fn test_clear_range_2_width() {
        const LEN: usize = 64;
        const INNER_BITS: usize = usize::BITS as usize;
        const OUTER_BITS: usize = INNER_BITS * LEN;
        let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
        for j in 0..OUTER_BITS {
            bit_array.set(j);
            assert_eq!(bit_array.get(j), true);
        }

        for i in 0..OUTER_BITS - 1 {
            let mut bit_array: BitArray<INNER_BITS> = BitArray::new();
            for j in 0..OUTER_BITS {
                bit_array.set(j);
                assert_eq!(bit_array.get(j), true);
            }
            bit_array.clear_range(i, i + 2);
            for j in 0..OUTER_BITS {
                assert_eq!(bit_array.get(j), !(j == i || j == i + 1));
            }
        }
    }
}
