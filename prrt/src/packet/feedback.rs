use super::PacketType;


struct FeedbackHeaders {
    r#type: PacketType,
    flags: u8,

    // 32 bit sequence number
    ack_sequence_number: u32,
    // 32 bit tsecr
    tsecr: u32,
    // 32+32 bit SGE model
    alpha: f32,
    beta: f32,
}
const FEEDBACK_HEADER_LENGTH: usize = 1 + 4 + 4 + 4 + 4;

impl FeedbackHeaders {
    fn write_into(&self, bytes: &mut[u8]) {
        // Byte 0
        bytes[0] = self.flags | self.r#type as u8;
        // Byte 1,2,3,4
        bytes[1..=4].copy_from_slice(&self.ack_sequence_number.to_le_bytes());
        // Byte 5,6,7,8
        bytes[5..=8].copy_from_slice(&self.tsecr.to_le_bytes());
        // Byte 9,10,11,12
        bytes[9..=12].copy_from_slice(&self.alpha.to_le_bytes());
        // Byte 13,14,15,16
        bytes[13..=16].copy_from_slice(&self.beta.to_le_bytes());
    }

    fn read_from(bytes: &[u8]) -> Result<Self, ()> {
        Ok(Self {
            // Byte 0
            r#type: PacketType::from_u8(bytes[0] & 0b00000011)?, // Err on invalid type
            flags: bytes[0] & 0b11111100,
            // Byte 1,2,3,4
            ack_sequence_number: u32::from_le_bytes(bytes[1..=4].try_into().unwrap()),
            tsecr: u32::from_le_bytes(bytes[5..=8].try_into().unwrap()),
            alpha: f32::from_le_bytes(bytes[9..=12].try_into().unwrap()),
            beta: f32::from_le_bytes(bytes[13..=16].try_into().unwrap()),
        })
    }
}



struct FeedbackPacket {
    headers: FeedbackHeaders,
    bytes: Vec<u8>,
}


impl FeedbackPacket {
    pub fn new(ack_sequence_number: u32, tsecr: u32, alpha: f32, beta: f32) -> Self {
        // Then Create the Header structs
        let headers: FeedbackHeaders = FeedbackHeaders {
            r#type: PacketType::Feedback,
            flags: 0,
            ack_sequence_number,
            tsecr,
            alpha,
            beta,
        };
        // Allocate the packet bytes.
        let mut bytes: Vec<u8> = Vec::with_capacity(FEEDBACK_HEADER_LENGTH);
        // Prepopulate header bytes
        bytes.extend_from_slice(&[0u8; FEEDBACK_HEADER_LENGTH ]);
        // Populate header values
        headers.write_into(&mut bytes[0..FEEDBACK_HEADER_LENGTH]);
        
        Self {
            headers,
            bytes,
        }
    }

    pub fn to_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ()> {
        if bytes.len() < FEEDBACK_HEADER_LENGTH  {
            return Err(()); // Err on invalid size.
        }
        Ok(Self { 
            headers: FeedbackHeaders::read_from(&bytes[0..FEEDBACK_HEADER_LENGTH])?, // Err on invalid type
            bytes,
        })
    }
}