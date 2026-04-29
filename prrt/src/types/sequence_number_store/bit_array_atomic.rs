use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicUsize, Ordering};

/// AtomicWrappingBitArray
///
/// TODO: YOU MUST DEFINE LEN RELATIVE TO usize::BITS!!!! i really want const generic expressions feature to be merged, this is so annoying.
/// Note that LEN represents the number of inner elements, not total bits within this array.
#[derive(Debug)]
pub struct AtomicWrappingBitArray<const LEN: usize>(pub AtomicBitArray<LEN>);

impl<const LEN: usize> Default for AtomicWrappingBitArray<LEN> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const LEN: usize> Deref for AtomicWrappingBitArray<LEN> {
    type Target = AtomicBitArray<LEN>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<const LEN: usize> DerefMut for AtomicWrappingBitArray<LEN> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<const LEN: usize> AtomicWrappingBitArray<LEN> {
    pub const BITS: usize = AtomicBitArray::<LEN>::BITS;

    #[inline]
    pub fn new() -> Self {
        Self(AtomicBitArray::new())
    }

    pub fn set_range(&self, start: usize, end: usize) {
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

    pub fn clear_range(&self, start: usize, end: usize) {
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

/// inner types must implement this.
trait BitOperations {
    fn get_bit(&self, idx: usize) -> bool;
    fn set_bit(&self, idx: usize);
    fn clear_bit(&self, idx: usize);

    fn mask_range(start_j: usize, end_j: usize) -> usize;
    fn mask_leading(start_j: usize) -> usize;
    fn mask_trailing(end_j: usize) -> usize;

    // non-self functions
    #[inline(always)]
    fn bit_mask(idx: usize) -> usize {
        1 << idx
    }
}

impl BitOperations for AtomicUsize {
    #[inline(always)]
    fn get_bit(&self, idx: usize) -> bool {
        (self.load(Ordering::Relaxed) >> idx) & 1 != 0
    }

    #[inline(always)]
    fn set_bit(&self, idx: usize) {
        self.fetch_or(Self::bit_mask(idx), Ordering::Relaxed);
    }

    #[inline(always)]
    fn clear_bit(&self, idx: usize) {
        self.fetch_and(!Self::bit_mask(idx), Ordering::Relaxed);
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
        usize::MAX << len
    }
}

/// AtomicBitArray
///
/// TODO: YOU MUST DEFINE LEN RELATIVE TO usize::BITS!!!! i really want const generic expressions feature to be merged, this is so annoying.
/// Note that LEN represents the number of inner elements, not total bits within this array.
#[derive(Debug)]
#[repr(align(64))]
pub struct AtomicBitArray<const LEN: usize> {
    pub arr: Box<[AtomicUsize; LEN]>,
}

impl<const LEN: usize> Default for AtomicBitArray<LEN> {
    fn default() -> Self {
        Self {
            arr: Box::new(std::array::from_fn(|_| AtomicUsize::new(0))),
        }
    }
}

impl<const LEN: usize> AtomicBitArray<LEN> {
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
    pub fn set(&self, bit: usize) {
        debug_assert!(bit < Self::BITS, "index out of bounds: `set` in BitArray");
        let (i, j) = Self::index(bit);
        self.arr[i].set_bit(j);
    }

    #[inline(always)]
    pub fn clear(&self, bit: usize) {
        debug_assert!(bit < Self::BITS, "index out of bounds: `clear` in BitArray");
        let (i, j) = Self::index(bit);
        self.arr[i].clear_bit(j);
    }

    pub fn set_range(&self, start: usize, end: usize) {
        debug_assert!(
            start <= end && end <= Self::BITS && start < Self::BITS,
            "range index out of bounds: `set_range` in BitArray"
        );

        let (start_i, start_j) = Self::index(start);
        let (end_i, end_j) = Self::index(end);

        if start_i == end_i {
            // single inner
            self.arr[start_i].fetch_or(AtomicUsize::mask_range(start_j, end_j), Ordering::Relaxed);
        } else {
            // leading partial
            self.arr[start_i].fetch_or(AtomicUsize::mask_leading(start_j), Ordering::Relaxed);

            // dense
            for atomic in &self.arr[start_i + 1..end_i] {
                atomic.store(usize::MAX, Ordering::Relaxed);
            }

            // trailing partial
            if end_j != 0 {
                self.arr[end_i].fetch_or(AtomicUsize::mask_trailing(end_j), Ordering::Relaxed);
            }
        }
    }

    pub fn clear_range(&self, start: usize, end: usize) {
        debug_assert!(
            start <= end && end <= Self::BITS && start < Self::BITS,
            "range index out of bounds: `clear_range` in BitArray"
        );

        let (start_i, start_j) = Self::index(start);
        let (end_i, end_j) = Self::index(end);

        if start_i == end_i {
            // single inner
            self.arr[start_i]
                .fetch_and(!AtomicUsize::mask_range(start_j, end_j), Ordering::Relaxed);
        } else {
            // leading partial
            self.arr[start_i].fetch_and(!AtomicUsize::mask_leading(start_j), Ordering::Relaxed);
            // dense (limited vectorization benefit with end-start <= 255)
            for atomic in &self.arr[start_i + 1..end_i] {
                atomic.store(0, Ordering::Relaxed);
            }
            // trailing partial
            if end_j != 0 {
                self.arr[end_i].fetch_and(!AtomicUsize::mask_trailing(end_j), Ordering::Relaxed);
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
            (self.arr[start_i].load(Ordering::Relaxed) & AtomicUsize::mask_range(start_j, end_j))
                .count_ones()
        } else {
            // leading partial
            let mut count = (self.arr[start_i].load(Ordering::Relaxed)
                & AtomicUsize::mask_leading(start_j))
            .count_ones();
            // dense
            for inner in &self.arr[start_i + 1..end_i] {
                count += inner.load(Ordering::Relaxed).count_ones();
            }
            // trailing partial
            if end_j != 0 {
                count += (self.arr[end_i].load(Ordering::Relaxed)
                    & AtomicUsize::mask_trailing(end_j))
                .count_ones();
            }
            count
        }
    }
}
