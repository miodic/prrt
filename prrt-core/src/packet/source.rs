use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{
        BitFlag, FeedbackPacket, PacketHeader, PacketType, Padding,
    },
    types::{SequenceNumber, Timestamp, cache::TxDatagram},
};

#[derive(Debug)]
pub struct SourcePacket {
    pub datagram: TxDatagram, // Owns the single contiguous buffer
}

gen_packet_from!(SourcePacket(datagram) {
    packet_type: PacketType,
    _pad: Padding<4>,
    asap: BitFlag,
    desync: BitFlag,
    seq: SequenceNumber,
    t0: Timestamp,
    // TODO: create dynamic sized byte-align padding.
    deadline: Timestamp,
});

impl SourcePacket {
    /// The exact byte offset where the parity-protected data (end-to-end app headers + payload) begins.
    /// The macro automatically generates DEADLINE_OFFSET in bits.
    pub const PROTECTED_OFFSET_BYTES: usize = Self::DEADLINE_OFFSET / 8;

    pub fn from_datagram(datagram: TxDatagram) -> Result<Self, ()> {
        if datagram.len() < Self::PACKET_HEADER_BYTES {
            return Err(());
        }
        Ok(Self { datagram })
    }

    pub fn new(
        mut datagram: TxDatagram,
        sequence_number: SequenceNumber,
        deadline: Timestamp,
        is_sync: bool,
    ) -> Self {
        // The allocator gave the app a datagram with head_offset = PACKET_HEADER_BYTES.
        // claim that headroom to write our headers.
        datagram.head_offset -= Self::PACKET_HEADER_BYTES;

        let mut source_packet = SourcePacket { datagram };

        source_packet.set_packet_type(PacketType::Source).unwrap();
        source_packet.set_seq(sequence_number).unwrap();
        source_packet.set_deadline(deadline).unwrap();
        if !is_sync {
            source_packet.set_desync(BitFlag::ONE).unwrap();
        }

        source_packet
    }

    /// Returns the slice of the packet that is protected by Galois Field Parity.
    #[inline(always)]
    pub fn protected_slice(&self) -> &[u8] {
        &self.datagram[Self::PROTECTED_OFFSET_BYTES..]
    }

    /// Returns just the pure application payload (ignoring all PRRT headers).
    #[inline(always)]
    pub fn application_data_slice(&self) -> &[u8] {
        &self.datagram[Self::PACKET_HEADER_BYTES..]
    }

    /// Length of the parity-protected section.
    #[inline(always)]
    pub fn protected_len(&self) -> usize {
        self.datagram.len().saturating_sub(Self::PROTECTED_OFFSET_BYTES)
    }

    /// Access a byte for Galois Field encoding, simulating a 2-byte length prefix
    /// and infinite zero-padding at the tail.
    pub fn virtual_byte(&self, idx: usize) -> u8 {
        let len = self.protected_len();
        if idx == 0 {
            (len >> 8) as u8
        } else if idx == 1 {
            (len & 0xFF) as u8
        } else {
            let data_idx = idx - 2;
            if data_idx < len {
                self.protected_slice()[data_idx]
            } else {
                0 // Implicit zero-padding for packets shorter than the block's max length
            }
        }
    }

    pub fn ack(&self, now: Timestamp) -> FeedbackPacket {
        let mut feedback = FeedbackPacket::new();
        feedback.set_ack_sequence_number(self.seq().unwrap()).unwrap();
        feedback.set_t0(self.t0().unwrap()).unwrap();
        feedback.set_t1(now).unwrap();
        feedback
    }
}