use std::time::Duration;

use crate::packet::timestamp::Timestamp;

use super::PacketType;


#[derive(Clone, Copy)]
#[repr(u8)]
pub enum RedundancyPacketFlag {
    Flag1 = 0b00000100,
    Flag2 = 0b00001000,
    Flag3 = 0b00010000,
    Flag4 = 0b00100000,
    Flag5 = 0b01000000,
    Flag6 = 0b10000000,
}


struct RedundancyPacketHeader {
    // 2 bit packet type
    r#type: PacketType,
    // 6 bit flags
    flags: u8,

    // 32 bit timestamp
    timestamp: u32,
    // 32 bit base sequence number
    base_seq_number: u32,
    // 8 bit block index
    block_index: u8,
    // 8 bit k
    k: u8,
}
const REDUNDANCY_PACKET_HEADER_LENGTH: usize = 1 + 4 + 4 + 1 + 1;

impl RedundancyPacketHeader {
    fn write_into(&self, bytes: &mut[u8]) {
        // Byte 0
        bytes[0] = self.flags | self.r#type as u8;
        // Byte 1,2,3,4
        bytes[1..=4].copy_from_slice(&self.timestamp.to_le_bytes());
        // Byte 5,6,7,8
        bytes[5..=8].copy_from_slice(&self.base_seq_number.to_le_bytes());
        // Byte 9
        bytes[9] = self.block_index;
        // Byte 10
        bytes[10] = self.k;
    }

    fn read_from(bytes: &[u8]) -> Result<Self, ()> {
        Ok(Self {
            // Byte 0
            r#type: PacketType::from_u8(bytes[0] & 0b00000011)?, // Err on invalid type
            flags: bytes[0] & 0b11111100,
            // Byte 1,2,3,4
            timestamp: u32::from_le_bytes(bytes[1..=4].try_into().unwrap()),
            // Byte 5,6,7,8
            base_seq_number: u32::from_le_bytes(bytes[5..=8].try_into().unwrap()),
            // Byte 9
            block_index: bytes[9],
            // Byte 10
            k: bytes[10],
        })
    }
}



struct RedundancyPacket {
    redundancy_packet_header: RedundancyPacketHeader,
    bytes: Vec<u8>,
}


impl RedundancyPacket {
    pub fn from_payload(payload: Vec<u8>, sequence_number: u32, target_delay: Duration) -> Self {
        // First create a timestamp of the new packet.
        let timestamp: Timestamp = Timestamp::now();
        // Then Create the Header structs
        let redundancy_packet_header: RedundancyPacketHeader = RedundancyPacketHeader {
            r#type: PacketType::Redundancy,
            flags: 0,
            timestamp: todo!(),
            base_seq_number: todo!(),
            block_index: todo!(),
            k: todo!(),
        };
        // Allocate the packet bytes.
        let mut bytes: Vec<u8> = Vec::with_capacity(REDUNDANCY_PACKET_HEADER_LENGTH + payload.len());
        // Prepopulate header bytes
        bytes.extend_from_slice(&[0u8; REDUNDANCY_PACKET_HEADER_LENGTH]);
        // Populate header values
        redundancy_packet_header.write_into(&mut bytes[0..REDUNDANCY_PACKET_HEADER_LENGTH]);
        // Populate payload
        bytes.extend_from_slice(&payload);
        
        Self {
            redundancy_packet_header,
            bytes,
        }
    }

    pub fn to_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < REDUNDANCY_PACKET_HEADER_LENGTH {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { 
            redundancy_packet_header: RedundancyPacketHeader::read_from(&bytes[0..REDUNDANCY_PACKET_HEADER_LENGTH])?, // Err on invalid type
            bytes,
        })
    }


    /// The internal bytes refer to the payload, which includes the inner headers of the redundancy packet.
    pub fn internal_bytes(&self) -> &[u8] {
        &self.bytes[REDUNDANCY_PACKET_HEADER_LENGTH..]
    }

    
    pub fn set_flag(&mut self, flag: RedundancyPacketFlag) {
        self.bytes[0] |= flag as u8;
        self.redundancy_packet_header.flags |= flag as u8;
    }
    pub fn clear_flag(&mut self, flag: RedundancyPacketFlag) {
        self.bytes[0] &= !(flag as u8);
        self.redundancy_packet_header.flags &= !(flag as u8);
    }
    
    

}