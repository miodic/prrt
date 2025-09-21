use std::ops::RangeInclusive;

trait IntegerBounds {
    const MAX: Self;
    const MIN: Self;
}

macro_rules! impl_integer_bounds {
    ($($t:ty),*) => {
        $(
            impl IntegerBounds for $t {
                const MAX: Self = <$t>::MAX;
                const MIN: Self = <$t>::MIN;
            }
        )*
    };
}

impl_integer_bounds!(
    u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize
);

pub(crate) struct WrappingRangeInclusive<T> {
    start: T,
    end: T,
    current: Option<T>,
}

impl<T: Copy> From<RangeInclusive<T>> for WrappingRangeInclusive<T> {
    fn from(value: RangeInclusive<T>) -> Self {
        Self {
            start: *value.start(),
            end: *value.end(),
            current: Some(*value.start()),
        }
    }
}

impl<T: Copy> WrappingRangeInclusive<T> {
    pub fn start(&self) -> T {
        self.start
    }

    pub fn end(&self) -> T {
        self.end
    }
}

impl<T> Iterator for WrappingRangeInclusive<T>
where
    T: Copy + std::ops::Add<Output = T> + From<u8> + PartialEq + IntegerBounds,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        let current_val = self.current;
        match current_val {
            Some(t) => {
                if t == self.end {
                    // Ending
                    self.current = None;
                    Some(t)
                } else {
                    // Wrapping increment
                    self.current = Some(if t == T::MAX { T::MIN } else { t + 1.into() });
                    Some(t)
                }
            }
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_range_inclusive_test() {
        let range = WrappingRangeInclusive::from(254..=1u8);
        let mut iter = range.into_iter();
        assert_eq!(iter.next().unwrap(), 254);
        assert_eq!(iter.next().unwrap(), 255);
        assert_eq!(iter.next().unwrap(), 0);
        assert_eq!(iter.next().unwrap(), 1);
    }
}
