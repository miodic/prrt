use std::sync::Arc;

use crate::{encoder::block_encoder::BlockEncoder, packet::application::ApplicationPacket};

#[derive(Debug)]
pub(crate) struct BinaryBlockEncoder {}

impl BlockEncoder for BinaryBlockEncoder {
    fn encode_shard(
        &self,
        _idx: u8,
        _source_packets: &Vec<Arc<ApplicationPacket>>,
        _max_len: usize,
    ) -> Vec<u8> {
        todo!()
    }
}
