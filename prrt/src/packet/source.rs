use std::sync::Arc;

use prrt_packet_header_macro::gen_packet_from;

use crate::{
    constants::MTU,
    model::channel_loss_average_receiver::PaketLossRate,
    packet::{
        FeedbackPacket, PacketHeader, PacketType, Padding, application::ApplicationPacket,
        packet_buffer::PacketBuffer,
    },
    types::{SequenceNumber, Timestamp},
};

#[derive(Debug, Clone)]
pub struct SourcePacket {
    pub header: [u8; Self::PACKET_HEADER_BYTES],
    pub payload: Arc<ApplicationPacket>,
}

gen_packet_from!(SourcePacket(header) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    seq: SequenceNumber,
    tsval: Timestamp,
});

impl SourcePacket {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        // A source packet must contain at least 1 byte.
        if bytes.len() < Self::PACKET_HEADER_BYTES + 1 {
            return Err(());
        }
        let header: [u8; Self::PACKET_HEADER_BYTES] =
            bytes[..Self::PACKET_HEADER_BYTES].try_into().unwrap();

        let application_packet =
            ApplicationPacket::from_bytes_starting_from(bytes, Self::PACKET_HEADER_BYTES)?;

        Ok(Self {
            header,
            payload: Arc::new(application_packet),
        })
    }

    pub fn ack(&self, plr: PaketLossRate) -> FeedbackPacket {
        let mut feedback = FeedbackPacket::new();
        feedback
            .set_ack_sequence_number(self.seq().unwrap())
            .unwrap();
        feedback.set_tsecr(self.tsval().unwrap()).unwrap();
        feedback.set_plr(plr).unwrap();
        feedback
    }

    pub fn new(
        application_packet: Arc<ApplicationPacket>,
        sequence_number: SequenceNumber,
    ) -> Self {
        let mut source_packet = SourcePacket {
            header: [0u8; Self::PACKET_HEADER_BYTES],
            payload: application_packet,
        };

        source_packet.set_packet_type(PacketType::Source).unwrap();
        source_packet.set_seq(sequence_number).unwrap();

        source_packet
    }

    pub fn application_packet(&self) -> Arc<ApplicationPacket> {
        Arc::clone(&self.payload)
    }

    pub fn src_and_app_header(
        &self,
    ) -> [u8; Self::PACKET_HEADER_BYTES + ApplicationPacket::PACKET_HEADER_BYTES] {
        let mut ret = [0u8; Self::PACKET_HEADER_BYTES + ApplicationPacket::PACKET_HEADER_BYTES];
        ret[..Self::PACKET_HEADER_BYTES].copy_from_slice(&self.header);
        ret[Self::PACKET_HEADER_BYTES
            ..Self::PACKET_HEADER_BYTES + ApplicationPacket::PACKET_HEADER_BYTES]
            .copy_from_slice(&self.payload.header);
        ret
    }
}
