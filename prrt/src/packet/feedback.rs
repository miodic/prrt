use prrt_packet_header_macro::gen_packet_from;

use crate::{
    model::channel_loss_average_receiver::PaketLossRate,
    packet::{PacketHeader, PacketType, Padding},
    types::{SequenceNumber, Timestamp},
};

pub struct FeedbackPacket {
    pub bytes: Vec<u8>,
}

gen_packet_from!(FeedbackPacket {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    ack_sequence_number: SequenceNumber,
    tsecr: Timestamp,
    plr: PaketLossRate,
});

impl FeedbackPacket {
    pub fn new() -> Self {
        let mut feedback_packet = Self {
            bytes: vec![0u8; Self::PACKET_HEADER_BYTES],
        };
        feedback_packet
            .set_packet_type(PacketType::Feedback)
            .unwrap();
        feedback_packet
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { bytes })
    }
}
