use crate::constants::MAX_N;
use crate::packet::{ParityPacket, source::SourcePacket};

use alloc::{sync::Arc, vec, vec::Vec};
use gf_block_coder::matrix::*;
use hashbrown::HashSet;
use alloc::collections::BTreeSet;

#[derive(Debug)]
enum DecodableBytes {
    SourcePacket(Arc<SourcePacket>),
    ParityPacket(ParityPacket),
    None,
}


impl DecodableBytes {
    pub fn is_some(&self) -> bool {
        match self {
            DecodableBytes::SourcePacket(_) | DecodableBytes::ParityPacket(_) => true,
            DecodableBytes::None => false,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            DecodableBytes::SourcePacket(sp) => sp.datagram.len() + SourcePacket::PACKET_HEADER_BYTES,
            DecodableBytes::ParityPacket(pp) => pp.datagram.len(),
            DecodableBytes::None => 0,
        }
    }

    pub fn virtual_byte(&self, idx: usize) -> u8 {
        match self {
            DecodableBytes::SourcePacket(sp) => sp.virtual_byte(idx),
            DecodableBytes::ParityPacket(pp) => {
                let offset = ParityPacket::PACKET_HEADER_BYTES + idx;
                if offset < pp.datagram.len() {
                    pp.datagram[offset]
                } else {
                    0
                }
            },
            DecodableBytes::None => panic!("Tried to read bytes from nonexisting packet."),
        }
    }
}

#[derive(Debug)]
pub struct BlockDecoder {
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
        let mut packets: Vec<DecodableBytes> = Vec::with_capacity(k);
        packets.resize_with(k, || DecodableBytes::None);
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

    pub fn insert_source_packet(&mut self, source_packet: Arc<SourcePacket>, position: usize) -> bool {
        if self.column_id_set.contains(&position) { return false; }
        if self.filled() { return true; }
        if position < self.k {
            if self.packets[position].is_some() {
                let swap_target = self.open_cols.pop_first().unwrap();
                self.packets.swap(position, swap_target);
                self.column_ids.swap(position, swap_target);
            }
            self.packets[position] = DecodableBytes::SourcePacket(source_packet);
            self.column_ids[position] = position;
            self.open_cols.remove(&position);
            self.column_id_set.insert(position);
        } else {
            panic!("Tried to insert source packet in parity position")
        }
        self.filled()
    }

    pub fn insert_parity_packet(&mut self, parity_packet: ParityPacket) -> bool {
        let position = Into::<u8>::into(parity_packet.block_index().unwrap()) as usize + self.k;
        if self.column_id_set.contains(&position) { return false; }
        if self.filled() { return true; }
        if position >= self.k {
            let target = self.open_cols.pop_first().unwrap();
            self.parity_packet_length = parity_packet.datagram.len().saturating_sub(ParityPacket::PACKET_HEADER_BYTES);
            self.packets[target] = DecodableBytes::ParityPacket(parity_packet);
            self.column_ids[target] = position;
            self.column_id_set.insert(position);
        } else {
            panic!("Tried to insert parity packet in source position")
        }
        self.filled()
    }

    pub fn decode(&mut self,) -> Result<Vec<(usize, SourcePacket)>, ()> {
        if !self.filled() { panic!("Cannot decode, missing packets."); }

        let mut decoder_matrix: Vec<Vec<u8>> = Vec::with_capacity(self.k);
        let mut inverted_matrix = vec![vec![0u8; self.k]; self.k];
        for c in 0..self.k {
            let col_id = self.column_ids[c];
            if col_id < self.k {
                decoder_matrix.push(vec![0; self.k]);
                decoder_matrix[c][c] = 1;
            } else {
                decoder_matrix.push(gf8_cauchy_col((col_id - self.k) as u8, self.k as u8));
            }
            inverted_matrix[c][c] = 1;
        }

        for i in 0..self.k {
            if self.column_ids[i] < self.k {
                for j in (0..self.k).filter(|&j| j != i && self.column_ids[j] >= self.k) {
                    let factor = decoder_matrix[j][i];
                    for r in 0..self.k {
                        decoder_matrix[j][r] ^= gf8_mul(decoder_matrix[i][r], factor);
                        inverted_matrix[j][r] ^= gf8_mul(inverted_matrix[i][r], factor)
                    }
                }
            } else {
                let divisor = decoder_matrix[i][i];
                if divisor == 0 { return Err(()); }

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

        
        let mut missing_cols = [0u8; MAX_N as usize];
        let mut missing_count = 0;
        
        let mut parity_targets = [0u8; MAX_N as usize];
        let mut parity_count = 0;
        
        for i in 0..self.k {
            if self.column_ids[i] >= self.k { 
                missing_cols[missing_count] = i as u8;
                missing_count += 1;
            }
        }
        for j in 0..self.k {
            if let DecodableBytes::ParityPacket(_) = self.packets[j] { 
                parity_targets[parity_count] = j as u8;
                parity_count += 1;
            }
        }

        // 2. Expand the parity datagrams so we can safely write the reconstructed bytes into them
        let max_write_len = SourcePacket::PROTECTED_OFFSET_BYTES + self.parity_packet_length.saturating_sub(2);
        for i in 0..parity_count {
            let target = parity_targets[i];
            if let DecodableBytes::ParityPacket(pp) = &mut self.packets[target as usize] {
                if pp.datagram.capacity() < max_write_len { return Err(()); }
                pp.datagram.set_len(max_write_len);
            }
        }

        // 3. Create meta data arrays
        let mut lengths = [[0u8; 2]; MAX_N as usize];
        let mut avail = [0u8; MAX_N as usize];

        // 4. GF decoding loop - ITERATING BACKWARDS for safe in-place replacement
        if self.parity_packet_length > 0 {
            for r in (0..self.parity_packet_length).rev() {
                // Read all inputs first
                for j in 0..self.k {
                    avail[j] = self.packets[j].virtual_byte(r);
                }

                // Compute and overwrite using our tracked counts
                for idx in 0..missing_count {
                    let i = missing_cols[idx];
                    let mut rec = 0u8;
                    for j in 0..self.k {
                        rec ^= gf8_mul(avail[j], inverted_matrix[i as usize][j]);
                    }

                    if r == 0 { lengths[i as usize][0] = rec; } 
                    else if r == 1 { lengths[i as usize][1] = rec; } 
                    else {
                        let write_idx = SourcePacket::PROTECTED_OFFSET_BYTES + r - 2;
                        let target_parity_idx = parity_targets[idx];
                        if let DecodableBytes::ParityPacket(pp) = &mut self.packets[target_parity_idx as usize] {
                            pp.datagram[write_idx] = rec;
                        }
                    }
                }
            }
        }

        // 5. Extract modified buffers and convert them to SourcePackets
        let mut final_packets = alloc::vec::Vec::with_capacity(missing_count);
        for idx in 0..missing_count {
            let i = missing_cols[idx];
            let target_parity_idx = parity_targets[idx];
            let decodable = core::mem::replace(&mut self.packets[target_parity_idx as usize], DecodableBytes::None);
            
            if let DecodableBytes::ParityPacket(mut pp) = decodable {
                let orig_len = ((lengths[i as usize][0] as usize) << 8) | (lengths[i as usize][1] as usize);
                let max_possible_len = self.parity_packet_length.saturating_sub(2);
                
                if orig_len <= max_possible_len {
                    pp.datagram.set_len(SourcePacket::PROTECTED_OFFSET_BYTES + orig_len);
                    final_packets.push((i as usize, SourcePacket { datagram: pp.datagram }));
                }
            }
        }

        Ok(final_packets)
    }
}