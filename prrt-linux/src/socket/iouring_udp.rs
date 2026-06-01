use std::io::Error;
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::io::{AsRawFd, RawFd};

/// TODO: investigate open two UDP sockets bound to the same local port using SO_REUSEPORT?
pub struct Sock {
    s: UdpSocket,
}

impl Sock {
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;
        Ok(Sock { s })
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;
        Ok(Sock { s })
    }

    pub fn as_raw_fd(&self) -> RawFd {
        self.s.as_raw_fd()
    }
}