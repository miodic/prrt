use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{PacketHeader, PacketType, Padding, U8},
    types::SequenceNumber,
};

pub struct BlockAckPacket {
    pub bytes: [u8; Self::PACKET_HEADER_BYTES],
}

gen_packet_from!(BlockAckPacket(bytes) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    ack_sequence_number: SequenceNumber,
    k: U8,
});

impl BlockAckPacket {
    pub fn new(base_seqn: SequenceNumber, k: u8) -> Self {
        let mut block_ack_packet = Self {
            bytes: [0u8; Self::PACKET_HEADER_BYTES],
        };
        block_ack_packet
            .set_packet_type(PacketType::BlockAck)
            .unwrap();
        block_ack_packet.set_ack_sequence_number(base_seqn).unwrap();
        block_ack_packet.set_k(k.into()).unwrap();
        block_ack_packet
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(());
        }
        Ok(Self {
            bytes: bytes[..Self::PACKET_HEADER_BYTES].try_into().unwrap(),
        })
    }
}
