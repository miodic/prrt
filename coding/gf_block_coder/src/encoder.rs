use gf::gf8_mul;

use crate::matrix::gf8_cauchy_col;

#[derive(Debug)]
pub struct Encoder {
    packets: Vec<Vec<u8>>,
    max_len: usize,
}

impl Encoder {
    /// Creates a new encoder.
    pub fn new() -> Self {
        Self {
            packets: vec![],
            max_len: 0,
        }
    }

    /// Add a new source packet to the encoder.
    pub fn push(&mut self, p: Vec<u8>) {
        self.max_len = self.max_len.max(p.len());
        self.packets.push(p);
    }

    /// Encode the source packets to produce p parity packets.
    pub fn encode(&mut self, p: usize) -> Vec<Vec<u8>> {
        let k = self.packets.len();

        // TODO: fix variable length packets

        let mut parity: Vec<Vec<u8>> = vec![Vec::with_capacity(self.max_len); p];

        let mut encoder_matrix: Vec<Vec<u8>> = Vec::with_capacity(p);
        for c in 0..p {
            encoder_matrix.push(gf8_cauchy_col(c as u8, k as u8));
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

        return parity;
    }
}
