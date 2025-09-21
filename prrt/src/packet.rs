pub mod feedback;
pub mod parity;
pub mod simpleack;
pub mod source;

use std::time::Duration;

pub trait PacketHeader<const BITS: usize, const BYTES: usize> {
    const BITS: usize = BITS;
    const BYTES: usize = BYTES;

    // Infallible encode to fixed words.
    fn to_be_bytes(&self) -> [u8; BYTES];

    // Fallible decode from fixed words.
    fn from_be_bytes(bytes: [u8; BYTES]) -> Self;
}

pub(crate) use feedback::FeedbackPacket;
pub(crate) use parity::ParityPacket;
pub(crate) use simpleack::SimpleAckPacket;
pub(crate) use source::SourcePacket;

use crate::types::Timestamp;

/// PacketType defines the different types of packets in PRRT.
/// There should be at most 4 types, as this should serialize to 2 bits.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PacketType {
    Feedback = 0,
    Source = 1,
    Parity = 2,
    SimpleAck = 3,
}

impl PacketType {
    pub const fn from_u8(pt: u8) -> Result<Self, ()> {
        match pt {
            0 => Ok(Self::Feedback),
            1 => Ok(Self::Source),
            2 => Ok(Self::Parity),
            3 => Ok(Self::SimpleAck),
            _ => Err(()),
        }
    }
}

const PACKET_TYPE_MASK: u8 = 0b00000011;

impl PacketHeader<2, 1> for PacketType {
    fn to_be_bytes(&self) -> [u8; 1] {
        [*self as u8 & PACKET_TYPE_MASK]
    }

    fn from_be_bytes(bytes: [u8; 1]) -> Self {
        PacketType::from_u8(bytes[0] & PACKET_TYPE_MASK).unwrap() // TODO: this should not be an unwrap.
    }
}

#[non_exhaustive]
pub enum Packet {
    SourcePacket(SourcePacket),
    ParityPacket(ParityPacket),
    FeedbackPacket(FeedbackPacket),
    SimpleAck(SimpleAckPacket),
}

pub enum DataPacket {
    SourcePacket(SourcePacket),
    ParityPacket(ParityPacket),
}
impl DataPacket {
    pub fn timestamp_now(&mut self) {
        match self {
            DataPacket::SourcePacket(source_packet) => {
                source_packet.set_tsval(Timestamp::now()).unwrap()
            }
            DataPacket::ParityPacket(parity_packet) => {
                parity_packet.set_tsval(Timestamp::now()).unwrap()
            }
        }
    }
}

impl Packet {
    pub fn from(bytes: Vec<u8>) -> Result<Self, ()> {
        const SRC: u8 = PacketType::Source as u8;
        const PAR: u8 = PacketType::Parity as u8;
        const FEE: u8 = PacketType::Feedback as u8;
        const ACL: u8 = PacketType::SimpleAck as u8;
        match bytes[0] & 0b11 {
            SRC => match SourcePacket::from_bytes(bytes) {
                Ok(p) => Ok(Packet::SourcePacket(p)),
                Err(_) => Err(()),
            },
            PAR => match ParityPacket::from_bytes(bytes) {
                Ok(p) => Ok(Packet::ParityPacket(p)),
                Err(_) => Err(()),
            },
            FEE => match FeedbackPacket::from_bytes(bytes) {
                Ok(p) => Ok(Packet::FeedbackPacket(p)),
                Err(_) => Err(()),
            },
            ACL => match SimpleAckPacket::from_bytes(bytes) {
                Ok(p) => Ok(Packet::SimpleAck(p)),
                Err(_) => Err(()),
            },
            _ => Err(()),
        }
    }
}

impl AsRef<[u8]> for Packet {
    fn as_ref(&self) -> &[u8] {
        match self {
            Packet::SourcePacket(source_packet) => &source_packet.bytes,
            Packet::ParityPacket(parity_packet) => &parity_packet.bytes,
            Packet::FeedbackPacket(feedback_packet) => &feedback_packet.bytes,
            Packet::SimpleAck(simpleack_packet) => &simpleack_packet.bytes,
        }
    }
}

impl AsRef<[u8]> for DataPacket {
    fn as_ref(&self) -> &[u8] {
        match self {
            DataPacket::SourcePacket(source_packet) => &source_packet.bytes,
            DataPacket::ParityPacket(parity_packet) => &parity_packet.bytes,
        }
    }
}

#[derive(Debug)]
pub enum ControllerMessage {
    Configuration((f64, Duration)),
    Buffer((Vec<u8>, Timestamp)),
}

// Generic u8 header
#[derive(Debug)]
pub(crate) struct U8 {
    value: u8,
}

impl From<u8> for U8 {
    fn from(value: u8) -> Self {
        Self { value }
    }
}

impl PacketHeader<8, 1> for U8 {
    fn to_be_bytes(&self) -> [u8; 1] {
        [self.value]
    }

    fn from_be_bytes(bytes: [u8; 1]) -> Self {
        Self { value: bytes[0] }
    }
}

impl From<U8> for u8 {
    fn from(val: U8) -> Self {
        val.value
    }
}

// Generic u16 header
pub(crate) struct U16 {
    value: u16,
}

impl From<u16> for U16 {
    fn from(value: u16) -> Self {
        Self { value }
    }
}

impl From<U16> for u16 {
    fn from(val: U16) -> u16 {
        val.value
    }
}

impl PacketHeader<16, 2> for U16 {
    fn to_be_bytes(&self) -> [u8; 2] {
        self.value.to_be_bytes()
    }

    fn from_be_bytes(bytes: [u8; 2]) -> Self {
        Self {
            value: u16::from_be_bytes(bytes),
        }
    }
}

#[derive(Clone, Copy)]
struct Padding<const BITS: usize> {}

impl<const BITS: usize> PacketHeader<BITS, 0> for Padding<BITS> {
    const BITS: usize = BITS;
    const BYTES: usize = 0;

    fn to_be_bytes(&self) -> [u8; 0] {
        [0; 0]
    }

    fn from_be_bytes(_bytes: [u8; 0]) -> Self {
        Self {}
    }
}

#[derive(Clone, Copy)]
struct BitFlag {
    pub value: u8,
}

impl PacketHeader<1, { 1usize.div_ceil(8) }> for BitFlag {
    fn to_be_bytes(&self) -> [u8; 1] {
        self.value.to_be_bytes()
    }

    fn from_be_bytes(bytes: [u8; 1]) -> Self {
        Self {
            value: u8::from_be_bytes(bytes),
        }
    }
}
