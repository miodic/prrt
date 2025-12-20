use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{PacketHeader, PacketType, Padding, U8},
    types::{SequenceNumber, Timestamp},
};

#[derive(Debug, Clone)]
pub struct ParityPacket {
    pub bytes: Vec<u8>,
}

gen_packet_from!(ParityPacket(bytes) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    tsval: Timestamp,
    base_sequence_number: SequenceNumber,
    block_index: U8,
    block_k: U8,
});

impl ParityPacket {
    pub(crate) fn new(
        payload: &[u8],
        base_sequence_number: SequenceNumber,
        block_index: U8,
        k: U8,
    ) -> Self {
        let mut bytes = Vec::with_capacity(Self::PACKET_HEADER_BYTES + payload.len());
        bytes.extend_from_slice(&[0u8; Self::PACKET_HEADER_BYTES]);
        bytes.extend_from_slice(payload);
        let mut parity_packet = ParityPacket { bytes };

        parity_packet.set_packet_type(PacketType::Parity).unwrap();
        parity_packet
            .set_base_sequence_number(base_sequence_number)
            .unwrap();
        parity_packet.set_block_index(block_index).unwrap();
        parity_packet.set_block_k(k).unwrap();

        parity_packet
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { bytes })
    }

    // TODO: this is not good enough
    pub fn internal_bytes(mut self) -> Vec<u8> {
        self.bytes.split_off(Self::PACKET_HEADER_BYTES)
    }
}
