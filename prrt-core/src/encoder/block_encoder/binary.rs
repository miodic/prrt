
use alloc::sync::Arc;

use crate::{encoder::block_encoder::BlockEncoder, packet::SourcePacket, types::cache::ParityDatagram};

#[derive(Debug)]
pub(crate) struct BinaryBlockEncoder {}

impl BlockEncoder for BinaryBlockEncoder {
    fn encode_shard(&self, col_idx: u8, source_packets: &[Arc<SourcePacket>], virtual_len: usize, mut datagram: ParityDatagram) -> ParityDatagram {
        todo!()
    }
}
