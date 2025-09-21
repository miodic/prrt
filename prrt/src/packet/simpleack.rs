use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{PacketHeader, PacketType, Padding},
    types::SequenceNumber,
};

pub struct SimpleAckPacket {
    pub bytes: Vec<u8>,
}

gen_packet_from!(SimpleAckPacket {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    ack_sequence_number: SequenceNumber,
});

impl SimpleAckPacket {
    pub fn new(seq: SequenceNumber) -> Self {
        let mut feedback_packet = Self {
            bytes: vec![0u8; Self::PACKET_HEADER_BYTES],
        };
        feedback_packet
            .set_packet_type(PacketType::SimpleAck)
            .unwrap();
        feedback_packet.set_ack_sequence_number(seq).unwrap();
        feedback_packet
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { bytes })
    }
}
