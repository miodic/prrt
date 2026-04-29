use std::sync::Arc;

use crate::{encoder::block_encoder::BlockEncoder, packet::application::ApplicationPacket};

use gf_block_coder::matrix::*;

#[derive(Debug)]
pub(crate) struct CauchyMdsBlockEncoder;

impl CauchyMdsBlockEncoder {
    pub fn new() -> Self {
        Self
    }
}

impl BlockEncoder for CauchyMdsBlockEncoder {
    fn encode_shard(
        &self,
        col_idx: u8,
        source_packets: &[Arc<ApplicationPacket>],
        virtual_len: usize,
    ) -> Vec<u8> {
        let k = source_packets.len();

        let encoder_col = gf8_cauchy_col(col_idx, k as u8);

        let mut parity_shard = Vec::with_capacity(virtual_len);

        for packet_byte in 0..virtual_len {
            let mut res = 0;
            for i in 0..k {
                res ^= gf8_mul(source_packets[i].virtual_byte(packet_byte), encoder_col[i]);
            }

            parity_shard.push(res);
        }

        parity_shard
    }
}
