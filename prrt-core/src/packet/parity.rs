use prrt_packet_header_macro::gen_packet_from;

use crate::{
    packet::{PacketHeader, PacketType, Padding, U8},
    types::{SequenceNumber, cache::ParityDatagram},
};

#[derive(Debug)]
pub struct ParityPacket {
    pub datagram: ParityDatagram,
}

gen_packet_from!(ParityPacket(datagram) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
    base_sequence_number: SequenceNumber,
    block_index: U8,
    block_k: U8,
});

impl ParityPacket {
    pub(crate) fn new(
        mut datagram: ParityDatagram,
        base_sequence_number: SequenceNumber,
        block_index: U8,
        k: U8,
    ) -> Self {
        datagram.head_offset = datagram.head_offset
            .checked_sub(Self::PACKET_HEADER_BYTES)
            .expect("Buffer headroom exhausted: insufficient space for packet header");
        let mut parity_packet: ParityPacket = ParityPacket { datagram };
        
        parity_packet.set_packet_type(PacketType::Parity).unwrap();
        parity_packet.set_base_sequence_number(base_sequence_number).unwrap();
        parity_packet.set_block_index(block_index).unwrap();
        parity_packet.set_block_k(k).unwrap();

        parity_packet
    }

    pub fn from_datagram(datagram: ParityDatagram) -> Result<Self, ()> {
        if datagram.len() < Self::PACKET_HEADER_BYTES { return Err(()); }
        Ok(Self { datagram })
    }
}
