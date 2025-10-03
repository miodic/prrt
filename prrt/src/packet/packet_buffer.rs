use prrt_packet_header_macro::gen_packet_from;

use crate::{
    constants::MTU,
    packet::{PacketHeader, PacketType, Padding},
};

pub struct PacketBuffer {
    pub bytes: Box<[u8; MTU]>,
}

gen_packet_from!(PacketBuffer(bytes) {
    packet_type: PacketType,
    _pad: Padding<6>, // Field names starting with underscore dont generate accessors.
});

impl PacketBuffer {
    pub fn new() -> Self {
        Self {
            bytes: vec![0u8; MTU].into_boxed_slice().try_into().unwrap(),
        }
    }
}

impl AsMut<[u8]> for PacketBuffer {
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[..]
    }
}
