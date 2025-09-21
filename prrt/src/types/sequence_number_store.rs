use crate::types::sequence_number::SEQUENCE_NUMBER_BITS;

pub(crate) mod bit_array;
pub use bit_array::WrappingBitArray;

pub(crate) mod bit_array_atomic;
pub use bit_array_atomic::AtomicWrappingBitArray;

//
/// (Number of SequenceNumbers divided by usize::BITS).ceil()
///
/// - 16 bit Seqn = 8   KiB
/// - 24 bit Seqn = 2   MiB
/// - 32 bit Seqn = 512 MiB
const SEQ_NR_STORE_INNER_COUNT: usize = {
    let count_u128 = (1u128 << SEQUENCE_NUMBER_BITS).div_ceil(usize::BITS as u128);
    assert!(
        count_u128 <= usize::MAX as u128,
        "Cannot cast SEQ_NR_STORE_INNER_COUNT to usize"
    );
    count_u128 as usize
};
//(SequenceNumber::MASK as usize).div_ceil(usize::BITS as usize);

pub type SequenceNumberStore = WrappingBitArray<SEQ_NR_STORE_INNER_COUNT>;

pub type AtomicSequenceNumberStore = AtomicWrappingBitArray<SEQ_NR_STORE_INNER_COUNT>;
