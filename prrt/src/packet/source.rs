use prrt_packet_header_macro::gen_packet_from;

use crate::{
    model::channel_loss_average_receiver::PaketLossRate,
    packet::{FeedbackPacket, PacketHeader, PacketType, Padding},
    types::{SequenceNumber, Timestamp},
};

#[derive(Debug, Clone)]
pub struct SourcePacket {
    pub bytes: Vec<u8>,
}

gen_packet_from!(SourcePacket {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    seq: SequenceNumber,
    tsval: Timestamp,
    deadline: Timestamp,
});

impl SourcePacket {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < Self::PACKET_HEADER_BYTES {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { bytes })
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

    pub fn new(payload: &[u8], sequence_number: SequenceNumber, deadline: Timestamp) -> Self {
        let mut bytes = Vec::with_capacity(Self::PACKET_HEADER_BYTES + payload.len());
        bytes.extend_from_slice(&[0u8; Self::PACKET_HEADER_BYTES]);
        bytes.extend_from_slice(payload);
        let mut source_packet = SourcePacket { bytes };

        source_packet.set_packet_type(PacketType::Source).unwrap();
        source_packet.set_seq(sequence_number).unwrap();
        source_packet.set_deadline(deadline).unwrap();

        source_packet
    }

    pub fn internal_bytes(&self) -> &[u8] {
        // if Timestamp is not aligned, it can span an additional byte.
        const TIMESTAMP_BYTES: usize =
            ((SourcePacket::DEADLINE_OFFSET % 8) + Timestamp::BITS).div_ceil(8);

        &self.bytes[Self::PACKET_HEADER_BYTES - TIMESTAMP_BYTES..]
    }

    pub fn payload(mut self) -> Vec<u8> {
        self.bytes.split_off(Self::PACKET_HEADER_BYTES)
    }

    pub fn strip_inner_header(mut packet: Vec<u8>) -> Option<(Timestamp, Vec<u8>)> {
        // if Timestamp is not aligned, it can span an additional byte.
        const TIMESTAMP_BYTES: usize =
            ((SourcePacket::DEADLINE_OFFSET % 8) + Timestamp::BITS).div_ceil(8);

        if packet.len() < TIMESTAMP_BYTES {
            return None; // TODO: figure out consistent Errors throughout the project.
        }

        // this is ugly, but safe and generic. Doesnt happen too often and is dominated by decoding, so this is fine.
        // TODO: i can optimize this by changing the signature of the setters/getters to accept a &[u8; PACKET_HEADER_BYTES]. this then is provided through a get_header_slice() function from above. This might be worth investigating as it gets rid of the setter/getter returning result every time. This then gets rid of the vec heap allocation and allows for better compiler optimizations.
        let mut tmp_src_bytes = vec![0; Self::PACKET_HEADER_BYTES];
        let timestamp_bytes: &[u8; TIMESTAMP_BYTES] =
            &packet[..TIMESTAMP_BYTES].try_into().unwrap();
        tmp_src_bytes[Self::PACKET_HEADER_BYTES - TIMESTAMP_BYTES..Self::PACKET_HEADER_BYTES]
            .copy_from_slice(timestamp_bytes);
        let tmp_src_packet = Self {
            bytes: tmp_src_bytes,
        };
        let deadline = tmp_src_packet.deadline().unwrap();

        Some((deadline, packet.split_off(TIMESTAMP_BYTES)))
    }
}
