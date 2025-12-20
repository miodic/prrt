use libc::{c_uint, c_void, iovec, mmsghdr, msghdr};
use std::io::{self, Error, Read, Write};
use std::mem::MaybeUninit;
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::io::AsRawFd;

#[derive(Debug)]
pub struct Sock {
    s: UdpSocket,
}

// Implement Read for Sock (delegates to UdpSocket::recv)
impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.s.recv(buf)
    }
}

// Implement Write for Sock (delegates to UdpSocket::send)
impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.s.send(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sock {
    fn new(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s: UdpSocket = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;
        s.set_nonblocking(true)?;

        Ok(Sock { s })
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        //println!("Hello udp recv Sock");
        Self::new(local_addr, remote_addr)
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        //println!("Hello udp send Sock");
        Self::new(local_addr, remote_addr)
    }

    /// Send a batch of mixed messages (either combined or separated header, payload)
    ///
    /// Explicitly require all slices to share the same lifetime for robustness with the unsafe context.
    pub fn send_batched<'a, const BATCH_SIZE: usize, const BATCH_SIZE_TIMES_TWO: usize>(
        &self,
        two_slice_messages: &'a [(&'a [u8], &'a [u8])],
        one_slice_messages: &'a [&'a [u8]],
    ) -> Result<(usize, usize), Error> {
        assert_eq!(BATCH_SIZE * 2, BATCH_SIZE_TIMES_TWO); // sad limitation of const generics.

        let total_messages = (two_slice_messages.len() + one_slice_messages.len()).min(BATCH_SIZE);
        if total_messages == 0 {
            return Ok((0, 0));
        }

        // 1. Stack-allocated fixed-size arrays (no heap)
        let mut iovecs_buf: [MaybeUninit<iovec>; BATCH_SIZE_TIMES_TWO] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE_TIMES_TWO];
        let mut msghdrs_buf: [MaybeUninit<msghdr>; BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE];
        let mut mmsgs_buf: [MaybeUninit<mmsghdr>; BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE];

        unsafe {
            let mut iovec_index = 0;
            let mut msg_idx = 0;
            let two_slice_count = two_slice_messages.len().min(total_messages);

            // 2. Process all two-slice messages (header + payload)
            for (slice1, slice2) in two_slice_messages.iter().take(two_slice_count) {
                let start_iovec = iovec_index;

                // Write first slice
                iovecs_buf[iovec_index].write(iovec {
                    iov_base: slice1.as_ptr() as *mut c_void,
                    iov_len: slice1.len(),
                });
                iovec_index += 1;

                // Write second slice
                iovecs_buf[iovec_index].write(iovec {
                    iov_base: slice2.as_ptr() as *mut c_void,
                    iov_len: slice2.len(),
                });
                iovec_index += 1;

                msghdrs_buf[msg_idx].write({
                    let mut hdr: msghdr = std::mem::zeroed();
                    hdr.msg_iov = iovecs_buf[start_iovec].as_mut_ptr();
                    hdr.msg_iovlen = 2;
                    hdr
                });

                mmsgs_buf[msg_idx].write({
                    let mut mmsg: mmsghdr = std::mem::zeroed();
                    mmsg.msg_hdr = *msghdrs_buf[msg_idx].as_ptr();
                    mmsg
                });

                msg_idx += 1;
            }

            // 3. Process one-slice messages (up to remaining batch space)
            let remaining = total_messages - msg_idx;
            let one_slice_count = one_slice_messages.len().min(remaining);
            for slice in one_slice_messages.iter().take(one_slice_count) {
                let start_iovec = iovec_index;

                iovecs_buf[iovec_index].write(iovec {
                    iov_base: slice.as_ptr() as *mut c_void,
                    iov_len: slice.len(),
                });
                iovec_index += 1;

                msghdrs_buf[msg_idx].write({
                    let mut hdr: msghdr = std::mem::zeroed();
                    hdr.msg_iov = iovecs_buf[start_iovec].as_mut_ptr();
                    hdr.msg_iovlen = 1;
                    hdr
                });

                mmsgs_buf[msg_idx].write({
                    let mut mmsg: mmsghdr = std::mem::zeroed();
                    mmsg.msg_hdr = *msghdrs_buf[msg_idx].as_ptr();
                    mmsg
                });

                msg_idx += 1;
            }

            let fd = self.s.as_raw_fd();

            // 4. Call sendmmsg to send all messages
            let result = libc::sendmmsg(
                fd,
                mmsgs_buf.as_mut_ptr() as *mut mmsghdr,
                msg_idx as c_uint,
                0,
            );

            // 5. Handle the syscall return value and return
            if result < 0 {
                Err(Error::last_os_error())
            } else {
                let total_sent = result as usize;

                // We send two_slice first, then one_slice.
                let two_sent = total_sent.min(two_slice_count);
                let one_sent = total_sent.saturating_sub(two_slice_count);

                Ok((two_sent, one_sent))
            }
        }
    }

    /// receive BATCH_SIZE packets into buffers that have capacity MTU.
    pub fn receive_batched<T, const MTU: usize, const BATCH_SIZE: usize>(
        &self,
        buffers: &mut [T; BATCH_SIZE],
    ) -> Result<(usize, [usize; BATCH_SIZE]), Error>
    where
        T: AsMut<[u8]>,
    {
        // 1. Stack-allocated fixed-size arrays (no heap)
        let mut iovecs_buf: [MaybeUninit<iovec>; BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE];
        let mut msghdrs_buf: [MaybeUninit<msghdr>; BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE];
        let mut mmsgs_buf: [MaybeUninit<mmsghdr>; BATCH_SIZE] =
            [const { MaybeUninit::uninit() }; BATCH_SIZE];

        // keeps track of the number of bytes written per packet inside BATCH_SIZE
        let mut sizes: [usize; BATCH_SIZE] = [0; BATCH_SIZE];

        unsafe {
            // 2. Initialize iovec, msghdr, and mmsghdr structures
            for i in 0..BATCH_SIZE {
                // Setup iovec pointing to buffer
                iovecs_buf[i].write(iovec {
                    iov_base: buffers[i].as_mut().as_mut_ptr() as *mut c_void,
                    iov_len: MTU,
                });

                // Setup msghdr
                msghdrs_buf[i].write({
                    let mut hdr: msghdr = std::mem::zeroed();
                    hdr.msg_iov = iovecs_buf[i].as_mut_ptr();
                    hdr.msg_iovlen = 1;
                    hdr.msg_name = std::ptr::null_mut();
                    hdr.msg_namelen = 0;
                    hdr.msg_control = std::ptr::null_mut();
                    hdr.msg_controllen = 0;
                    hdr
                });

                // Setup mmsghdr
                mmsgs_buf[i].write({
                    let mut mmsg: mmsghdr = std::mem::zeroed();
                    mmsg.msg_hdr = *msghdrs_buf[i].as_ptr();
                    mmsg.msg_len = 0;
                    mmsg
                });
            }

            let fd = self.s.as_raw_fd();

            // 3. Call recvmmsg with MSG_DONTWAIT for non-blocking behavior
            let result = libc::recvmmsg(
                fd,
                mmsgs_buf.as_mut_ptr() as *mut mmsghdr,
                BATCH_SIZE as c_uint,
                libc::MSG_DONTWAIT,
                std::ptr::null_mut(), // No timeout
            );

            // 4. Handle the syscall return value
            if result < 0 {
                return Err(Error::last_os_error());
            }
            let num_received = result as usize;

            // 5. Extract received sizes from mmsghdr
            for i in 0..num_received {
                let msg = mmsgs_buf[i].assume_init_ref();
                sizes[i] = msg.msg_len as usize;
            }

            // 6. return
            Ok((num_received, sizes))
        }
    }

    pub fn send(&self, message: &[u8]) -> Result<usize, Error> {
        self.s.send(message)
    }

    pub fn receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.s.recv(buffer)
    }
}
