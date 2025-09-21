use crate::encoder::block_code::BlockEncoder;

// Import your custom MDS encoder - adjust the path as needed
use gf_block_coder::encoder::BlockEncoder as CustomMdsEncoder;

#[derive(Debug)]
pub(crate) struct CauchyMdsBlockEncoder;

impl CauchyMdsBlockEncoder {
    pub fn new() -> Self {
        Self
    }
}

impl BlockEncoder for CauchyMdsBlockEncoder {
    fn encode_shard(&self, idx: u8, source_packets: &[Vec<u8>], max_len: usize) -> Vec<u8> {
        CustomMdsEncoder::encode_shard(idx, source_packets, max_len)
    }
}
