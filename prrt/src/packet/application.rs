use std::ops::{Index, IndexMut};

use prrt_packet_header_macro::gen_packet_from;

use crate::packet::PacketHeader;
use crate::types::Timestamp;

#[derive(Debug, Clone)]
pub struct ApplicationPacket {
    pub header: [u8; Self::PACKET_HEADER_BYTES],
    pub payload: Vec<u8>,
    // Payload may contain unrelated bytes of len `payload_start` as a prefix.
    pub payload_start: usize,
}

gen_packet_from!(ApplicationPacket(header) {
    deadline: Timestamp,
});

impl ApplicationPacket {
    pub fn new(payload: Vec<u8>, deadline: Timestamp) -> Self {
        let mut application_packet = ApplicationPacket {
            header: [0u8; Self::PACKET_HEADER_BYTES],
            payload,
            payload_start: 0,
        };
        application_packet.set_deadline(deadline).unwrap();
        application_packet
    }

    pub fn from_bytes_starting_from(bytes: Vec<u8>, start: usize) -> Result<Self, ()> {
        // An application packet must have at least 1 byte.
        if bytes.len().saturating_sub(start) < Self::PACKET_HEADER_BYTES + 1 {
            return Err(());
        }

        let header: [u8; Self::PACKET_HEADER_BYTES] = bytes
            [start..start + Self::PACKET_HEADER_BYTES]
            .try_into()
            .unwrap();

        Ok(Self {
            header,
            payload: bytes,
            payload_start: start + Self::PACKET_HEADER_BYTES,
        })
    }

    pub fn payload(mut self) -> Vec<u8> {
        self.payload.drain(..self.payload_start);
        self.payload
    }

    pub fn payload_slice(&self) -> &[u8] {
        &self.payload[self.payload_start..]
    }

    pub fn len(&self) -> usize {
        self.payload.len() - self.payload_start + self.header.len()
    }
}

impl Index<usize> for ApplicationPacket {
    type Output = u8;
    fn index(&self, idx: usize) -> &Self::Output {
        if idx < Self::PACKET_HEADER_BYTES {
            &self.header[idx]
        } else {
            &self.payload[idx + self.payload_start - Self::PACKET_HEADER_BYTES]
        }
    }
}

impl IndexMut<usize> for ApplicationPacket {
    fn index_mut(&mut self, idx: usize) -> &mut Self::Output {
        if idx < Self::PACKET_HEADER_BYTES {
            &mut self.header[idx]
        } else {
            &mut self.payload[idx + self.payload_start - Self::PACKET_HEADER_BYTES]
        }
    }
}
