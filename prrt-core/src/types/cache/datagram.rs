use core::ops::{Deref, DerefMut};
use crate::types::cache::mpsc_recycle::BufferGuard;

#[derive(Debug)]
pub struct Datagram<const N: usize> {
    guard: BufferGuard<N>,
    pub head_offset: usize,
    pub tail_offset: usize,
}

impl<const N: usize> Datagram<N> {
    pub fn new(guard: BufferGuard<N>, head_offset: usize, tail_offset: usize) -> Self {
        Self {
            guard,
            head_offset,
            tail_offset,
        }
    }

    #[inline(always)]
    pub fn capacity(&self) -> usize {
        self.guard.as_ref().bytes.len().saturating_sub(self.head_offset)
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.tail_offset.saturating_sub(self.head_offset)
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sets the length of the payload from the current head_offset
    #[inline(always)]
    pub fn set_len(&mut self, len: usize) {
        self.tail_offset = self.head_offset + len;
    }

    /// Exposes the pool index of the underlying buffer to map io_uring Buffer IDs
    #[inline(always)]
    pub fn index(&self) -> usize {
        self.guard.index()
    }
}

impl<const N: usize> Deref for Datagram<N> {
    type Target = [u8];

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        &self.guard.as_ref().bytes[self.head_offset..self.tail_offset]
    }
}

impl<const N: usize> DerefMut for Datagram<N> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.guard.as_mut().bytes[self.head_offset..self.tail_offset]
    }
}