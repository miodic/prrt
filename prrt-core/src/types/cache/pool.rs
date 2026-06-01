use alloc::sync::Arc;
use crate::constants::INITIAL_PACKET_STORE_CAPACITY;
use crate::packet::source::SourcePacket;
use crate::types::cache::mpsc_recycle::{BufferGuard, MpscConsumer, MpscProducer, PacketRecycle};
use crate::types::cache::datagram::Datagram;

pub type GlobalBufferPool = PacketRecycle<INITIAL_PACKET_STORE_CAPACITY>;
pub type TxBufferGuard = BufferGuard<INITIAL_PACKET_STORE_CAPACITY>;

pub type TxDatagram = Datagram<INITIAL_PACKET_STORE_CAPACITY>;
pub type RxDatagram = Datagram<INITIAL_PACKET_STORE_CAPACITY>;
pub type ParityDatagram = Datagram<INITIAL_PACKET_STORE_CAPACITY>;

/// A handle for the application to request pre-allocated buffers.
pub struct PacketBufferAllocator {
    consumer: MpscConsumer<INITIAL_PACKET_STORE_CAPACITY>,
    producer: MpscProducer<INITIAL_PACKET_STORE_CAPACITY>,
}

impl PacketBufferAllocator {
    pub fn new(pool: &Arc<GlobalBufferPool>) -> Self {
        let (consumer, producer) = pool.split();
        Self {
            consumer,
            producer,
        }
    }

    /// Fetches a zero-allocation buffer from the slab. 
    /// Returns None if the pool is currently exhausted (backpressure).
    #[inline(always)]
    pub fn get_tx_buffer(&mut self) -> Option<TxDatagram> {
        let index = self.consumer.pop()?;
        
        let guard = BufferGuard::new(index, self.producer.clone()); 
        
        let head_offset = SourcePacket::PACKET_HEADER_BYTES;
        Some(TxDatagram::new(guard, head_offset, head_offset))
    }
}