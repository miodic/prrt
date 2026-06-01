use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::cell::UnsafeCell;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::types::cache::packet_buffer::PacketBuffer;

const EMPTY_MARKER: usize = usize::MAX;

#[derive(Debug)]
#[repr(align(64))]
struct CachePadded<T>(T);


/// Lock-free index pool. `N` must be a power of two.
#[derive(Debug)]
pub struct MpscIndexPool<const N: usize> {
    tail: CachePadded<AtomicUsize>, 
    slots: alloc::boxed::Box<[AtomicUsize]>,
}
/// Single consumer handle.
pub struct MpscConsumer<const N: usize> {
    pool: Arc<PacketRecycle<N>>,
    head: usize, // Thread-local index
}

/// Multi-producer handle.
#[derive(Clone, Debug)]
pub struct MpscProducer<const N: usize> {
    pool_ptr: NonNull<PacketRecycle<N>>,
}

unsafe impl<const N: usize> Send for MpscProducer<N> {}
unsafe impl<const N: usize> Sync for MpscProducer<N> {}

impl<const N: usize> MpscIndexPool<N> {
    /// Creates a pool pre-filled with indices `0` to `N - 1`.
    pub fn new_prefilled() -> Self {
        assert!(N > 0 && (N & (N - 1)) == 0, "N must be a power of 2");
        assert!(N < EMPTY_MARKER, "N is too large");

        let mut slots = Vec::with_capacity(N);
        for i in 0..N {
            slots.push(AtomicUsize::new(i));
        }

        Self {
            tail: CachePadded(AtomicUsize::new(N)),
            slots: slots.into_boxed_slice(),
        }
    }
}

impl<const N: usize> MpscProducer<N> {
    /// Pushes an index back into the pool.
    #[inline(always)]
    pub fn push(&self, index: usize) {
        unsafe {
            let pool = self.pool_ptr.as_ref();
            let slot = pool.index_pool.tail.0.fetch_add(1, Ordering::Relaxed);
            pool.index_pool.slots[slot & (N - 1)].store(index, Ordering::Release);
        }
    }
}

impl<const N: usize> MpscConsumer<N> {
    /// Pops an index from the pool.
    #[inline(always)]
    pub fn pop(&mut self) -> Option<usize> {
        let index_pos = self.head & (N - 1);
        let val = self.pool.index_pool.slots[index_pos].load(Ordering::Acquire);

        if val == EMPTY_MARKER {
            return None; // Queue is empty
        }

        self.pool.index_pool.slots[index_pos].store(EMPTY_MARKER, Ordering::Relaxed);
        self.head = self.head.wrapping_add(1);

        Some(val)
    }
}

#[derive(Debug)]
pub struct PacketRecycle<const N: usize> {
    index_pool: MpscIndexPool<N>,
    pub(crate) buffers: Vec<UnsafeCell<PacketBuffer>>,
}

unsafe impl<const N: usize> Sync for PacketRecycle<N> {}
unsafe impl<const N: usize> Send for PacketRecycle<N> {}

impl<const N: usize> PacketRecycle<N> {
    pub fn new() -> Arc<Self> {
        let mut buffers = Vec::with_capacity(N);
        for _ in 0..N {
            buffers.push(UnsafeCell::new(PacketBuffer::new()));
        }

        Arc::new(Self {
            index_pool: MpscIndexPool::new_prefilled(),
            buffers,
        })
    }

    /// Splits the pool into a Consumer (Receiver) and Producer (Recycler)
    pub fn split(self: &Arc<Self>) -> (MpscConsumer<N>, MpscProducer<N>) {
        let pool_ptr = NonNull::new(Arc::as_ptr(self) as *mut _).unwrap();
        (
            MpscConsumer { pool: Arc::clone(self), head: 0 },
            MpscProducer { pool_ptr }
        )
    }

    /// Fetches the physical buffer.
    #[inline(always)]
    pub(crate) unsafe fn get_buffer_mut(&mut self, index: usize) -> &mut PacketBuffer {
        unsafe { &mut *self.buffers[index].get() }
    }
}

#[derive(Debug)]
pub struct BufferGuard<const N: usize> {
    index: usize,
    producer: MpscProducer<N>,
}

impl<const N: usize> BufferGuard<N> {
    pub fn new(index: usize, producer: MpscProducer<N>) -> Self {
        Self { index, producer }
    }

    /// Read-only access to the physical PacketBuffer
    #[inline(always)]
    pub fn as_ref(&self) -> &PacketBuffer {
        unsafe { &*self.producer.pool_ptr.as_ref().buffers[self.index].get() }
    }

    #[inline(always)]
    pub fn as_mut(&mut self) -> &mut PacketBuffer {
        unsafe { self.producer.pool_ptr.as_mut().get_buffer_mut(self.index) }
    }

    /// Read-only access to the internal pool index
    #[inline(always)]
    pub fn index(&self) -> usize {
        self.index
    }
}

impl<const N: usize> Drop for BufferGuard<N> {
    /// Automatically recycle the buffer index when the datagram goes out of scope
    #[inline(always)]
    fn drop(&mut self) {
        self.producer.push(self.index);
    }
}