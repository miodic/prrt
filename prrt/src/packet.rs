pub mod application;
pub mod blockack;
pub mod feedback;
pub mod packet_buffer;
pub mod parity;
pub mod source;

#[derive(Debug, Clone)]
pub enum PacketError {
    TruncatedHeader,
}

impl std::fmt::Display for PacketError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TruncatedHeader => write!(f, "Packet buffer too small"),
        }
    }
}

impl std::error::Error for PacketError {}

pub trait PacketHeader<const BITS: usize, const BYTES: usize> {
    const BITS: usize = BITS;
    const BYTES: usize = BYTES;

    // Infallible encode to fixed words.
    fn to_be_bytes(&self) -> [u8; BYTES];

    // Fallible decode from fixed words.
    fn from_be_bytes(bytes: [u8; BYTES]) -> Self;
}

pub(crate) use blockack::BlockAckPacket;
pub(crate) use feedback::FeedbackPacket;
pub(crate) use parity::ParityPacket;
pub(crate) use source::SourcePacket;

/// PacketType defines the different types of packets in PRRT.
/// There should be at most 4 types, as this should serialize to 2 bits.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PacketType {
    Feedback = 0,
    Source = 1,
    Parity = 2,
    BlockAck = 3,
}

impl PacketType {
    pub const fn from_u8(pt: u8) -> Result<Self, ()> {
        match pt {
            0 => Ok(Self::Feedback),
            1 => Ok(Self::Source),
            2 => Ok(Self::Parity),
            3 => Ok(Self::BlockAck),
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

pub enum DataPacket {
    SourcePacket(SourcePacket),
    ParityPacket(ParityPacket),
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

// Generic u64 header
pub(crate) struct U64 {
    value: u64,
}

impl From<u64> for U64 {
    fn from(value: u64) -> Self {
        Self { value }
    }
}

impl From<U64> for u64 {
    fn from(val: U64) -> u64 {
        val.value
    }
}

impl PacketHeader<64, 8> for U64 {
    fn to_be_bytes(&self) -> [u8; 8] {
        self.value.to_be_bytes()
    }

    fn from_be_bytes(bytes: [u8; 8]) -> Self {
        Self {
            value: u64::from_be_bytes(bytes),
        }
    }
}

// Generic u64 header
pub(crate) struct Probability32 {
    pub value: u32,
}

impl From<f64> for Probability32 {
    fn from(value: f64) -> Self {
        let value = (value.clamp(0.0, 1.0) * u32::MAX as f64) as u32;
        Self { value }
    }
}

impl From<Probability32> for f64 {
    fn from(val: Probability32) -> f64 {
        val.value as f64 / u32::MAX as f64
    }
}

impl PacketHeader<32, 4> for Probability32 {
    fn to_be_bytes(&self) -> [u8; 4] {
        self.value.to_be_bytes()
    }

    fn from_be_bytes(bytes: [u8; 4]) -> Self {
        Self {
            value: u32::from_be_bytes(bytes),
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
pub struct BitFlag {
    pub value: u8,
}

impl BitFlag {
    pub const ZERO: BitFlag = BitFlag { value: 0 };
    pub const ONE: BitFlag = BitFlag { value: 1 };

    pub fn is_set(&self) -> bool {
        self.value != 0
    }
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
