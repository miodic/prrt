use std::collections::{BTreeSet, HashSet};

use gf::{gf8_div, gf8_mul};

use crate::matrix::gf8_cauchy_col;

//use crate::matrix::SystematicVandermondeMatrix;

#[derive(Debug)]
pub struct BlockDecoder {
    k: usize,
    packets: Vec<Vec<u8>>,
    open_cols: BTreeSet<usize>,
    pub column_ids: Vec<usize>,
    column_id_set: HashSet<usize>,
}

impl BlockDecoder {
    pub fn new(k: usize) -> Self {
        debug_assert_ne!(k, 0);
        let packets: Vec<Vec<u8>> = vec![Vec::with_capacity(0); k];
        Self {
            k,
            packets,
            open_cols: (0..k).collect(),
            column_ids: vec![usize::MAX; k],
            column_id_set: HashSet::new(),
        }
    }

    #[inline]
    pub fn filled(&self) -> bool {
        self.open_cols.is_empty()
    }

    /// insert a new packet into the decoder.  
    /// returns true if k packets have been accumulated.  
    /// ignores surplus or duplicate packet insertions.  
    /// Assumes the packet length of every packet to be equal.  
    /// TODO: do partial matrix inversion here, this reduces latency by quite a bit.  
    /// TODO: research the O(n^2) matrix inversion of Cauchy matrices and if it can be applied to our systematic coding.
    ///
    /// We need to place all systematic columns in their original position, since our inversion assumes pivot points to be in place.
    /// Since it is possible to receive packets out-of-order, we need to handle the case where a non-systematic packet occupies a systematic spot.
    /// The heuristic we use is the distance distribution of out-of-order packets, we insert non-systematic packets into the first open spot.
    pub fn insert(&mut self, position: usize, shard: Vec<u8>) -> bool {
        if self.column_id_set.contains(&position) {
            // packet has already been inserted.
            return false;
        } else if self.filled() {
            // decoder does not need the packet.
            return true;
        } else {
            // insert a packet.
            if position < self.k {
                // insert a systematic packet, `position` < self.k
                if !self.packets[position].is_empty() {
                    // packet position is occupied
                    // it can only be occupied with a non-systematic packet
                    // move the packet to first open position
                    let swap_target = self.open_cols.pop_first().unwrap();
                    self.packets.swap(position, swap_target);
                    self.column_ids.swap(position, swap_target);
                }
                self.packets[position] = shard;
                self.column_ids[position] = position;
                self.open_cols.remove(&position);
                self.column_id_set.insert(position);
            } else {
                // insert a non-systematic packet, `position` >= self.k
                // we insert into the first open position.
                let target = self.open_cols.pop_first().unwrap();
                self.packets[target] = shard;
                self.column_ids[target] = position;
                self.column_id_set.insert(position);
            }
        }

        self.filled()
    }

    /// Decode should only be called when insert returned true.
    /// decodes and reconstructs the `k` received packets.
    /// TODO: figure out if we really want to return a Result here.
    #[allow(clippy::needless_range_loop)]
    pub fn decode(mut self) -> Result<Vec<Vec<u8>>, ()> {
        debug_assert_ne!(self.packets.len(), 0);
        if !self.filled() {
            panic!("Cannot decode, missing packets.");
        }

        // compute decoder matrix
        //let sys_vdm_m = SystematicVandermondeMatrix::new(self.k, self.n).unwrap();

        let mut decoder_matrix: Vec<Vec<u8>> = Vec::with_capacity(self.k);
        let mut inverted_matrix = vec![vec![0u8; self.k]; self.k];
        for c in 0..self.k {
            let col_id = self.column_ids[c];
            if col_id < self.k {
                // systematic
                decoder_matrix.push(vec![0; self.k]);
                decoder_matrix[c][c] = 1;
            } else {
                // non-systematic,
                decoder_matrix.push(gf8_cauchy_col((col_id - self.k) as u8, self.k as u8));
                //decoder_matrix.push(sys_vdm_m.get_col(col_id).unwrap());
            }
            // init inverted matrix as identity
            inverted_matrix[c][c] = 1;
        }

        // invert the decoder_matrix
        for i in 0..self.k {
            if self.column_ids[i] < self.k {
                // we are operating on a systematic column
                // we can skip the normalization.

                // this for loop does not need to consider other systematic columns.
                // this is very efficient for sparse matrices <=> many systematic columns
                for j in (0..self.k).filter(|&j| j != i && self.column_ids[j] >= self.k) {
                    let factor = decoder_matrix[j][i];
                    for r in 0..self.k {
                        decoder_matrix[j][r] ^= gf8_mul(decoder_matrix[i][r], factor);
                        inverted_matrix[j][r] ^= gf8_mul(inverted_matrix[i][r], factor)
                    }
                }
            } else {
                // this is a non-systematic column
                let divisor = decoder_matrix[i][i];
                // we cannot assume the divisor is not 0 due to the systematic vandermonde construction.
                // if the divisor is 0, the matrix is not invertible, thus we return an error.
                if divisor == 0 {
                    return Err(());
                }

                for j in 0..self.k {
                    decoder_matrix[i][j] = gf8_div(decoder_matrix[i][j], divisor);
                    inverted_matrix[i][j] = gf8_div(inverted_matrix[i][j], divisor);
                }
                for j in (0..self.k).filter(|&j| j != i) {
                    let factor = decoder_matrix[j][i];
                    for r in 0..self.k {
                        decoder_matrix[j][r] ^= gf8_mul(decoder_matrix[i][r], factor);
                        inverted_matrix[j][r] ^= gf8_mul(inverted_matrix[i][r], factor)
                    }
                }
            }
        }

        
        if cfg!(debug_assertions) {
            for i in 0..self.k {
                debug_assert_eq!(decoder_matrix[i][i], 1);
                for j in (0..self.k).filter(|&j| j != i) {
                    debug_assert_eq!(decoder_matrix[i][j], 0);
                }
            }
        }
        // allocate memory for non-systematic packets, dont allocate for systematic packets.
        let mut decoded_packets: Vec<Vec<u8>> = (0..self.k)
            .map(|i| {
                Vec::with_capacity(if self.column_ids[i] >= self.k {
                    self.packets[0].len()
                } else {
                    0
                })
            })
            .collect();

        // reconstruct non-systematic packets to `decoded_packets` with `inverted_matrix`:
        for r in 0..self.packets[0].len() {
            for i in 0..self.k {
                if self.column_ids[i] >= self.k {
                    // correcting non-systematic packet.
                    let mut rec = 0u8;
                    for j in 0..self.k {
                        rec ^= gf8_mul(self.packets[j][r], inverted_matrix[i][j]);
                    }
                    decoded_packets[i].push(rec);
                }
            }
        }
        // move systematic packets to `decoded_packets`
        for (i, item) in decoded_packets.iter_mut().enumerate().take(self.k) {
            if self.column_ids[i] < self.k {
                *item = std::mem::replace(&mut self.packets[i], Vec::with_capacity(0));
            }
        }
        Ok(decoded_packets)
    }
}
