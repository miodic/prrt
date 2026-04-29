use gf::gf8_mul;

//use crate::matrix::SystematicVandermondeMatrix;
use crate::matrix::gf8_cauchy_col;

/// Example BlockEncoder
#[derive(Debug, Default)]
pub struct BlockEncoder {
    packets: Vec<Vec<u8>>,
    pub max_len: usize,
    base_sequence_number: u32,
}

impl BlockEncoder {
    /// Creates a new encoder.
    pub fn new(base_sequence_number: u32) -> Self {
        Self {
            base_sequence_number,
            ..Default::default()
        }
    }

    /// Add a new source packet to the encoder.
    pub fn push(&mut self, p: Vec<u8>) {
        self.max_len = self.max_len.max(p.len());
        self.packets.push(p);
    }

    /// Encode the source packets to produce p parity packets.
    #[allow(clippy::needless_range_loop)]
    pub fn encode(&mut self, p: usize) -> Vec<Vec<u8>> {
        let k = self.packets.len();
        let _n = k + p;
        //let sys_vdm_m = SystematicVandermondeMatrix::new(k, n).unwrap();
        // TODO: fix variable length packets

        let mut parity: Vec<Vec<u8>> = vec![Vec::with_capacity(self.max_len); p];

        let mut encoder_matrix: Vec<Vec<u8>> = Vec::with_capacity(p);
        for c in 0..p {
            encoder_matrix.push(gf8_cauchy_col(c as u8, k as u8));
            //encoder_matrix.push(sys_vdm_m.get_col(c + k).unwrap())
        }

        for packet_byte in 0..self.max_len {
            for enc_col in 0..p {
                let mut res = 0;
                for i in 0..k {
                    // addmul
                    res ^= gf8_mul(self.packets[i][packet_byte], encoder_matrix[enc_col][i]);
                }
                parity[enc_col].push(res);
            }
        }

        parity
    }

    pub fn base_seq(&self) -> u32 {
        self.base_sequence_number
    }

    /// Encode a single parity shard at block position k + col_idx
    ///
    /// TODO: variable length packet encoding
    #[allow(clippy::needless_range_loop)]
    pub fn encode_shard(col_idx: u8, source_packets: &[Vec<u8>], max_len: usize) -> Vec<u8> {
        let k = source_packets.len();

        let encoder_col = gf8_cauchy_col(col_idx, k as u8);

        let mut parity_shard = Vec::with_capacity(max_len);

        for packet_byte in 0..max_len {
            let mut res = 0;
            for i in 0..k {
                res ^= gf8_mul(source_packets[i][packet_byte], encoder_col[i]);
            }

            parity_shard.push(res);
        }

        parity_shard
    }
}
