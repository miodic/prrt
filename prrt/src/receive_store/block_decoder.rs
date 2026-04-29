use std::sync::Arc;

use crate::packet::{ParityPacket, application::ApplicationPacket};

// Raw access to the underlying math
use gf_block_coder::matrix::*;

use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Debug)]
enum DecodableBytes {
    SourcePacket(Arc<ApplicationPacket>),
    ParityPacket(ParityPacket),
    None,
}
impl DecodableBytes {
    pub fn is_some(&self) -> bool {
        match self {
            DecodableBytes::SourcePacket(_application_packet) => true,
            DecodableBytes::ParityPacket(_parity_packet) => true,
            DecodableBytes::None => false,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            DecodableBytes::SourcePacket(application_packet) => application_packet.len(),
            DecodableBytes::ParityPacket(parity_packet) => {
                parity_packet.bytes.len() - ParityPacket::PACKET_HEADER_BYTES
            }
            DecodableBytes::None => 0,
        }
    }

    pub fn virtual_byte(&self, idx: usize) -> u8 {
        match self {
            DecodableBytes::SourcePacket(app_packet) => app_packet.virtual_byte(idx),
            DecodableBytes::ParityPacket(parity_packet) => {
                parity_packet.bytes[ParityPacket::PACKET_HEADER_BYTES + idx]
            }
            DecodableBytes::None => {
                panic!("Tried to read bytes from nonexisting packet.")
            }
        }
    }
}


#[derive(Debug)]
pub(crate) struct BlockDecoder {
    k: usize,
    packets: Vec<DecodableBytes>,
    open_cols: BTreeSet<usize>,
    pub column_ids: Vec<usize>,
    column_id_set: HashSet<usize>,
    parity_packet_length: usize,
}

impl BlockDecoder {
    pub fn new(k: usize) -> Self {
        debug_assert_ne!(k, 0);
        let packets: Vec<DecodableBytes> = vec![DecodableBytes::None; k];
        Self {
            k,
            packets,
            open_cols: (0..k).collect(),
            column_ids: vec![usize::MAX; k],
            column_id_set: HashSet::new(),
            parity_packet_length: 0,
        }
    }

    #[inline]
    pub fn filled(&self) -> bool {
        self.open_cols.is_empty()
    }

    /// insert a new source packet into the decoder.  
    /// returns true if k packets have been accumulated.  
    /// ignores surplus or duplicate packet insertions.  
    /// Assumes the packet length of every packet to be equal.  
    /// TODO: do partial matrix inversion here, this reduces latency by quite a bit.  
    /// TODO: research the O(n^2) matrix inversion of Cauchy matrices and if it can be applied to our systematic coding.
    ///
    /// We need to place all systematic columns in their original position, since our inversion assumes pivot points to be in place.
    /// Since it is possible to receive packets out-of-order, we need to handle the case where a non-systematic packet occupies a systematic spot.
    /// The heuristic we use is the distance distribution of out-of-order packets, we insert non-systematic packets into the first open spot.
    pub fn insert_source_packet(
        &mut self,
        application_packet: Arc<ApplicationPacket>,
        position: usize,
    ) -> bool {
        if self.column_id_set.contains(&position) {
            // packet has already been inserted.
            return false;
        } else if self.filled() {
            // decoder does not need the packet.
            return true;
        } else if position < self.k {
            // insert a systematic packet, `position` < self.k
            if self.packets[position].is_some() {
                // packet position is occupied
                // it can only be occupied with a non-systematic packet
                // move the packet to first open position
                let swap_target = self.open_cols.pop_first().unwrap();
                self.packets.swap(position, swap_target);
                self.column_ids.swap(position, swap_target);
            }
            self.packets[position] = DecodableBytes::SourcePacket(application_packet);
            self.column_ids[position] = position;
            self.open_cols.remove(&position);
            self.column_id_set.insert(position);
        } else {
            panic!("Tried to insert source packet in parity position")
        }
        self.filled()
    }

    /// insert a new parity packet into the decoder.  
    /// returns true if k packets have been accumulated.  
    /// ignores surplus or duplicate packet insertions.  
    /// Assumes the packet length of every packet to be equal.  
    /// TODO: do partial matrix inversion here, this reduces latency by quite a bit.  
    /// TODO: research the O(n^2) matrix inversion of Cauchy matrices and if it can be applied to our systematic coding.
    ///
    /// We need to place all systematic columns in their original position, since our inversion assumes pivot points to be in place.
    /// Since it is possible to receive packets out-of-order, we need to handle the case where a non-systematic packet occupies a systematic spot.
    /// The heuristic we use is the distance distribution of out-of-order packets, we insert non-systematic packets into the first open spot.
    pub fn insert_parity_packet(&mut self, parity_packet: ParityPacket) -> bool {
        let position = Into::<u8>::into(parity_packet.block_index().unwrap()) as usize + self.k;
        if self.column_id_set.contains(&position) {
            // packet has already been inserted.
            return false;
        } else if self.filled() {
            // decoder does not need the packet.
            return true;
        } else if position >= self.k {
            // insert a non-systematic packet, `position` >= self.k
            // we insert into the first open position.
            let target = self.open_cols.pop_first().unwrap();
            self.packets[target] = DecodableBytes::ParityPacket(parity_packet);
            self.parity_packet_length = self.packets[target].len();
            self.column_ids[target] = position;
            self.column_id_set.insert(position);
        } else {
            panic!("Tried to insert parity packet in source position")
        }
        self.filled()
    }

    /// Decode should only be called when insert returned true.
    /// decodes and reconstructs the `k` received packets.
    /// TODO: figure out if we really want to return a Result here.
    pub fn decode(self) -> Result<Vec<(usize, ApplicationPacket)>, ()> {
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

        #[allow(clippy::needless_range_loop)]
        if cfg!(debug_assertions) {
            for i in 0..self.k {
                debug_assert_eq!(decoder_matrix[i][i], 1);
                for j in (0..self.k).filter(|&j| j != i) {
                    debug_assert_eq!(decoder_matrix[i][j], 0);
                }
            }
        }

        // allocate packets that need to be decoded.
        let mut decoded_packets: Vec<(usize, [u8; 2], ApplicationPacket)> = (0..self.k)
            .filter_map(|i| {
                if self.column_ids[i] >= self.k {
                    let max_possible_bytes = self.parity_packet_length.saturating_sub(2);
                    Some((
                        i,
                        [0u8; 2], // Temporary storage for the virtual length prefix
                        ApplicationPacket {
                            header: [0u8; ApplicationPacket::PACKET_HEADER_BYTES],
                            payload: vec![
                                0u8;
                                max_possible_bytes.saturating_sub(ApplicationPacket::PACKET_HEADER_BYTES)
                            ],
                            payload_start: 0,
                        },
                    ))
                } else {
                    None
                }
            })
            .collect();

        // reconstruct non-systematic packets
        for r in 0..self.parity_packet_length {
            for (i, len_bytes, packet) in &mut decoded_packets {
                let mut rec = 0u8;
                #[allow(clippy::needless_range_loop)]
                for j in 0..self.k {
                    rec ^= gf8_mul(self.packets[j].virtual_byte(r), inverted_matrix[*i][j]);
                }
                
                if r == 0 {
                    len_bytes[0] = rec;
                } else if r == 1 {
                    len_bytes[1] = rec;
                } else {
                    // r >= 2 maps directly to the actual packet bytes due to 2-byte prefix length
                    let packet_idx = r - 2;
                    packet[packet_idx] = rec;
                }
            }
        }

        // Strip the padding by truncating the vectors to their decoded original lengths
        let final_packets: Vec<(usize, ApplicationPacket)> = decoded_packets
            .into_iter()
            .filter_map(|(i, len_bytes, mut packet)| {
                let orig_len = ((len_bytes[0] as usize) << 8) | (len_bytes[1] as usize);
                let max_possible_len = self.parity_packet_length.saturating_sub(2);
                
                // corruption check
                if orig_len <= max_possible_len {
                    // Calculate how long the payload should actually be
                    let target_payload_len = orig_len.saturating_sub(ApplicationPacket::PACKET_HEADER_BYTES);
                    
                    // no reallocation
                    packet.payload.truncate(target_payload_len);
                    
                    Some((i, packet))
                } else {
                    // Packet length was corrupted beyond the block boundary
                    None
                }
            })
            .collect();

        Ok(final_packets)
    }
}
