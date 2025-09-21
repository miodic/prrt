use crate::types::SequenceNumber;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// A data structure for efficiently storing and querying non-overlapping, sorted sequence number ranges.
/// Uses BTreeMap for better insertion/deletion performance and memory allocation characteristics.
#[derive(Debug, Clone)]
pub struct SequenceNumberRangeStore {
    // Key: start of range, Value: end of range
    ranges: BTreeMap<SequenceNumber, SequenceNumber>,
}

impl Default for SequenceNumberRangeStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SequenceNumberRangeStore {
    pub fn new() -> Self {
        Self {
            ranges: BTreeMap::new(),
        }
    }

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
        let mut to_merge = vec![];

        // 1. Determine start
        let mut start = *range.start();
        // we can remove this log(n) search when nightly #![feature(btree_cursors)] stabilizes (https://github.com/rust-lang/rust/issues/107540)
        let predecessor = self.ranges.range(..=range.start()).next_back();
        println!("predecessor {:?}", predecessor);
        // start at predecessor if it overlaps.
        if predecessor.is_some_and(|p| *p.1 >= range.start().prev()) {
            let predecessor_start = *predecessor.unwrap().0;
            start = predecessor_start;
            to_merge.push(predecessor_start);
        }

        // 2. Determine end
        let mut end = *range.end();
        // Accumulate overlapping
        for overlapping_range in self.ranges.range(*range.start()..) {
            // the range does not overlap, we are done merging.
            if *overlapping_range.0 > range.end().next() {
                break;
            }
            // the range overlaps
            to_merge.push(*overlapping_range.0);
            end = *overlapping_range.1.max(range.end());
        }

        // 3. Merge
        if to_merge.len() == 0 {
            // no overlaps, insert range directly
            self.ranges.insert(*range.start(), *range.end());
        } else {
            // remove all overlapping ranges and insert the merged range.
            // we can optimize this when nightly #![feature(btree_extract_if)] stabilizes (https://github.com/rust-lang/rust/issues/70530)
            for merging in to_merge {
                self.ranges.remove(&merging);
            }
            self.ranges.insert(start, end);
        }
    }

    pub fn contains(&self, seq: SequenceNumber) -> bool {
        self.ranges
            .range(..=seq)
            .next_back()
            .map_or(false, |(_start, &end)| seq <= end)
    }

    // Prune all ranges that have end < SequenceNumber, the start of the lowest remaining range should be set to threshold.
    pub fn prune(&mut self, threshold: SequenceNumber) {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        let mut store = SequenceNumberRangeStore {
            ranges: BTreeMap::new(),
        };
        store.insert_range(0.into()..=2.into());
        println!("{:?}", store);
        store.insert_range(4.into()..=5.into());
        println!("{:?}", store);
        store.insert_range(3.into()..=3.into());
        println!("{:?}", store);
    }
}
