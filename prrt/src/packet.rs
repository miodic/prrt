mod feedback;
mod redundancy;
mod source;

mod timestamp;


use std::{
    ops::{Index, IndexMut},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SOURCE_PACKET_HEADER_SIZE: usize = 9;
const PARITY_PACKET_HEADER_SIZE: usize = 11;
pub const MTU: usize = 1500;




/// PacketType defines the different types of packets in PRRT.
/// There should be at most 4 types, as this should serialize to 2 bits.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PacketType {
    Feedback = 0,
    Source = 1,
    Redundancy = 3,
}

impl PacketType {
    pub const fn from_u8(pt: u8) -> Result<Self, ()> {
        match pt {
            0 => Ok(Self::Feedback),
            1 => Ok(Self::Source),
            3 => Ok(Self::Redundancy),
            _ => Err(())
        }
    }
}




#[non_exhaustive]
pub enum Packet {
    SourcePacket(SourcePacket),
    ParityPacket(ParityPacket),
    FeedbackPacket(FeedbackPacket),
}

pub enum DataPacket {
    SourcePacket(SourcePacket),
    ParityPacket(ParityPacket),
}
impl DataPacket {
    pub fn timestamp_now(&mut self) {
        match self {
            DataPacket::SourcePacket(source_packet) => source_packet.timstamp_now(),
            DataPacket::ParityPacket(parity_packet) => parity_packet.timstamp_now(),
        }
    }
}

impl Packet {
    pub fn from(bytes: Vec<u8>) -> Option<Self> {
        match bytes[0] {
            PACKET_TYPE_SOURCE => match SourcePacket::from_raw(bytes) {
                Some(p) => Some(Packet::SourcePacket(p)),
                None => None,
            },
            PACKET_TYPE_REDUNDANCY => match ParityPacket::from_raw(bytes) {
                Some(p) => Some(Packet::ParityPacket(p)),
                None => None,
            },
            PACKET_TYPE_FEEDBACK => match FeedbackPacket::from_raw(bytes) {
                Some(p) => Some(Packet::FeedbackPacket(p)),
                None => None,
            },
            _ => None,
        }
    }
}

pub struct FeedbackPacket {
    headers: Vec<u8>,
}

impl FeedbackPacket {
    pub fn to_vec(self) -> Vec<u8> {
        self.headers
    }
    pub fn from_raw(bytes: Vec<u8>) -> Option<Self> {
        Some(FeedbackPacket { headers: bytes })
    }

    pub fn get_timestamp(&self) -> u32 {
        u32::from_le_bytes(self.headers[1..5].try_into().unwrap())
    }

    pub fn get_loss_rate(&self) -> f32 {
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&self.headers[5..5 + 4]);
        f32::from_le_bytes(bytes)
    }
}

#[derive(Clone)]
pub struct SourcePacket {
    data: Vec<u8>,
}

/// Clones payload into a Vec<u8> with reserved header space to prevent further reallocations.
impl SourcePacket {
    pub fn new(payload: &Vec<u8>, sequence_number: u32) -> Self {
        let mut data = Vec::with_capacity(payload.len() + SOURCE_PACKET_HEADER_SIZE);
        data.extend_from_slice(&vec![0; SOURCE_PACKET_HEADER_SIZE]);
        data.extend_from_slice(payload);
        data[0] = PACKET_TYPE_SOURCE;
        data[1..5].copy_from_slice(&sequence_number.to_le_bytes());
        Self { data }
    }
}

impl SourcePacket {
    #[inline(always)]
    pub fn timstamp_now(&mut self) {
        let now: u32 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros() as u32;
        self.data[1..5].copy_from_slice(&now.to_le_bytes());
    }

    pub fn from_raw(bytes: Vec<u8>) -> Option<Self> {
        Some(SourcePacket { data: bytes })
    }
    pub fn ack(&self, plr: f32) -> Vec<u8> {
        let plr_bytes = plr.to_le_bytes();

        FeedbackPacket::from_raw(vec![
            // Type
            PACKET_TYPE_FEEDBACK,
            // Timestamp
            self.data[1],
            self.data[2],
            self.data[3],
            self.data[4],
            // loss rate
            plr_bytes[0],
            plr_bytes[1],
            plr_bytes[2],
            plr_bytes[3],
        ])
        .unwrap()
        .to_vec()
    }

    pub fn payload(mut self) -> Vec<u8> {
        self.data.drain(..SOURCE_PACKET_HEADER_SIZE);
        self.data
    }

    pub fn sequence_number(&self) -> u32 {
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&self.data[1..1 + 4]);
        u32::from_le_bytes(bytes)
    }
}

pub struct ParityPacket {
    data: Vec<u8>,
}

impl ParityPacket {
    #[inline(always)]
    pub fn timstamp_now(&mut self) {
        let now: u32 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros() as u32;
        self.data[1..5].copy_from_slice(&now.to_le_bytes());
    }

    pub fn from_raw(bytes: Vec<u8>) -> Option<Self> {
        Some(ParityPacket { data: bytes })
    }

    pub fn new(payload: &Vec<u8>, block_index: u8, base_seq: u32, k: u8) -> Self {
        let base_seq_bytes = base_seq.to_le_bytes();

        let mut data = Vec::with_capacity(payload.len() + PARITY_PACKET_HEADER_SIZE);
        data.extend_from_slice(&vec![
            PACKET_TYPE_REDUNDANCY,
            0, // timestamp
            0, // timestamp
            0, // timestamp
            0, // timestamp
            block_index,
            k,
            base_seq_bytes[0],
            base_seq_bytes[1],
            base_seq_bytes[2],
            base_seq_bytes[3],
        ]);
        data.extend_from_slice(payload);
        Self { data }
    }

    pub fn ack(&self, plr: f32) -> Vec<u8> {
        let plr_bytes = plr.to_le_bytes();
        FeedbackPacket::from_raw(vec![
            // Type
            PACKET_TYPE_FEEDBACK,
            // Timestamp
            self.data[1],
            self.data[2],
            self.data[3],
            self.data[4],
            plr_bytes[0],
            plr_bytes[1],
            plr_bytes[2],
            plr_bytes[3],
        ])
        .unwrap()
        .to_vec()
    }

    pub fn block_index(&self) -> u8 {
        self.data[5]
    }

    pub fn k(&self) -> u8 {
        self.data[6]
    }

    pub fn base_sequence_number(&self) -> u32 {
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&self.data[7..7 + 4]);
        u32::from_le_bytes(bytes)
    }

    pub fn payload(mut self) -> Vec<u8> {
        self.data.drain(..PARITY_PACKET_HEADER_SIZE);
        self.data
    }
}

impl Index<usize> for ParityPacket {
    fn index(&self, index: usize) -> &Self::Output {
        &self.data[index + PARITY_PACKET_HEADER_SIZE]
    }

    type Output = u8;
}

impl IndexMut<usize> for ParityPacket {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.data[index + PARITY_PACKET_HEADER_SIZE]
    }
}

impl AsRef<[u8]> for Packet {
    fn as_ref(&self) -> &[u8] {
        match self {
            Packet::SourcePacket(source_packet) => &source_packet.data,
            Packet::ParityPacket(parity_packet) => &parity_packet.data,
            Packet::FeedbackPacket(feedback_packet) => &feedback_packet.headers,
        }
    }
}

impl AsRef<[u8]> for DataPacket {
    fn as_ref(&self) -> &[u8] {
        match self {
            DataPacket::SourcePacket(source_packet) => &source_packet.data,
            DataPacket::ParityPacket(parity_packet) => &parity_packet.data,
        }
    }
}

pub enum SchedulerMessage {
    Configuration((f64, Duration)),
    Buffer(Vec<u8>),
}
