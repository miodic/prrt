use crate::encoder::block_code::BlockEncoder;

#[derive(Debug)]
pub(crate) struct BinaryBlockEncoder {}

impl BlockEncoder for BinaryBlockEncoder {
    fn encode_shard(&self, _idx: u8, _source_packets: &[Vec<u8>], _max_len: usize) -> Vec<u8> {
        todo!()
    }
}
