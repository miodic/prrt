use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{PacketHeader, PacketType, Padding, U64},
    types::{SequenceNumber, Timestamp},
};

pub struct FeedbackPacket {
    pub bytes: [u8; Self::PACKET_HEADER_BYTES],
}

gen_packet_from!(FeedbackPacket(bytes) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    ack_sequence_number: SequenceNumber,
    t0: Timestamp,
    t1: Timestamp,
    t2: Timestamp,
    delivery_count: U64, // TODO: cast this to f32 to save 4 bytes
    source_packets_received: U64, // TODO: cast this to f32 to save 4 bytes
});

impl FeedbackPacket {
    pub fn new() -> Self {
        let mut feedback_packet = Self {
            bytes: [0u8; Self::PACKET_HEADER_BYTES],
        };
        feedback_packet
            .set_packet_type(PacketType::Feedback)
            .unwrap();
        feedback_packet
    }

    /// Construct a FeedbackPacket by copying the first Self::PACKET_HEADER_BYTES into a fixed size array.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(());
        }
        Ok(Self {
            bytes: bytes[..Self::PACKET_HEADER_BYTES].try_into().unwrap(),
        })
    }
}
