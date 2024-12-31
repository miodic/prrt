use std::time::Duration;

use crate::packet::timestamp::Timestamp;

use super::PacketType;


#[derive(Clone, Copy)]
#[repr(u8)]
pub enum SourcePacketFlag {
    Flag1 = 0b00000100,
    Flag2 = 0b00001000,
    Flag3 = 0b00010000,
    Flag4 = 0b00100000,
    Flag5 = 0b01000000,
    Flag6 = 0b10000000,
}

struct OuterPacketHeader {
    r#type: PacketType,
    flags: u8,

    // 32 bit sequence number
    sequence_number: u32,
    // 32 bit TSVal
    tsval: u32
}
const OUTER_PACKET_HEADER_LENGTH: usize = 1 + 4 + 4;
const TSVAL_START: usize = 1 + 4;

impl OuterPacketHeader {
    fn write_into(&self, bytes: &mut[u8]) {
        // Byte 0
        bytes[0] = self.flags | self.r#type as u8;
        // Byte 1,2,3,4
        bytes[1..=4].copy_from_slice(&self.sequence_number.to_le_bytes());
        // Byte 5,6,7,8
        bytes[5..=8].copy_from_slice(&self.tsval.to_le_bytes());
    }

    fn read_from(bytes: &[u8]) -> Result<Self, ()> {
        Ok(Self {
            // Byte 0
            r#type: PacketType::from_u8(bytes[0] & 0b00000011)?, // Err on invalid type
            flags: bytes[0] & 0b11111100,
            // Byte 1,2,3,4
            sequence_number: u32::from_le_bytes(bytes[1..=4].try_into().unwrap()),
            // Byte 5,6,7,8
            tsval: u32::from_le_bytes(bytes[1..=4].try_into().unwrap()),
        })
    }
}



struct InnerPacketHeader {
    // 32 bit deadline
    deadline: u32,
}
const INNER_PACKET_HEADER_LENGTH: usize = 4;

impl InnerPacketHeader {
    fn write_into(&self, bytes: &mut[u8]) {
        // Byte 0,1,2,3
        bytes[0..=3].copy_from_slice(&self.deadline.to_le_bytes());

    }

    fn read_from(bytes: &[u8]) -> Self {
        Self {
            // Byte 0,1,2,3
            deadline: u32::from_le_bytes(bytes[0..=3].try_into().unwrap()),
        }
    }
}




struct SourcePacket {
    outer_packet_header: OuterPacketHeader,
    inner_packet_header: InnerPacketHeader,
    bytes: Vec<u8>,
}


impl SourcePacket {
    pub fn from_payload(payload: Vec<u8>, sequence_number: u32, target_delay: Duration) -> Self {
        // First create a timestamp of the new packet.
        let packet_received: Timestamp = Timestamp::now();
        // Then Create the Header structs
        let outer_packet_header: OuterPacketHeader = OuterPacketHeader {
            r#type: PacketType::Source,
            flags: 0,
            sequence_number,
            tsval: 0, // tsval will be set in the sender.
        };
        let inner_packet_header: InnerPacketHeader = InnerPacketHeader {deadline: packet_received.timestamp_u32().wrapping_add(target_delay.as_micros() as u32)};
        // Allocate the packet bytes.
        let mut bytes: Vec<u8> = Vec::with_capacity(OUTER_PACKET_HEADER_LENGTH + INNER_PACKET_HEADER_LENGTH + payload.len());
        // Prepopulate header bytes
        bytes.extend_from_slice(&[0u8; OUTER_PACKET_HEADER_LENGTH + INNER_PACKET_HEADER_LENGTH]);
        // Populate header values
        outer_packet_header.write_into(&mut bytes[0..OUTER_PACKET_HEADER_LENGTH]);
        inner_packet_header.write_into(&mut bytes[OUTER_PACKET_HEADER_LENGTH..OUTER_PACKET_HEADER_LENGTH + INNER_PACKET_HEADER_LENGTH]);
        // Populate payload
        bytes.extend_from_slice(&payload);
        
        Self {
            outer_packet_header,
            inner_packet_header,
            bytes,
        }
    }

    pub fn to_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < OUTER_PACKET_HEADER_LENGTH + INNER_PACKET_HEADER_LENGTH {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { 
            outer_packet_header: OuterPacketHeader::read_from(&bytes[0..OUTER_PACKET_HEADER_LENGTH])?, // Err on invalid type
            inner_packet_header: InnerPacketHeader::read_from(&bytes[OUTER_PACKET_HEADER_LENGTH..OUTER_PACKET_HEADER_LENGTH + INNER_PACKET_HEADER_LENGTH]),
            bytes,
        })
    }

    /// Sets header and packet tsval to now in preparation to sending the packet.
    pub fn timstamp_now(&mut self) {
        let now = Timestamp::now().timestamp_u32();
        self.outer_packet_header.tsval = now;
        self.bytes[TSVAL_START..TSVAL_START+4].copy_from_slice(&now.to_le_bytes());
    }


    /// The internal bytes refer to the inner header + payload.
    /// These bytes are used to create parity packets, which use their own header.
    pub fn internal_bytes(&self) -> &[u8] {
        &self.bytes[OUTER_PACKET_HEADER_LENGTH..]
    }

    
    pub fn set_flag(&mut self, flag: SourcePacketFlag) {
        self.bytes[0] |= flag as u8;
        self.outer_packet_header.flags |= flag as u8;
    }
    pub fn clear_flag(&mut self, flag: SourcePacketFlag) {
        self.bytes[0] &= !(flag as u8);
        self.outer_packet_header.flags &= !(flag as u8);
    }
    
    

}