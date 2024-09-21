use std::io::Error;
use std::net::{SocketAddr, UdpSocket};

pub struct Sock {
    s: UdpSocket,
    remote_addr: SocketAddr,
    local_addr: SocketAddr,
}

impl Sock {
    pub fn new(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s: UdpSocket = UdpSocket::bind(local_addr)?;
        Ok(Sock {
            s,
            remote_addr,
            local_addr,
        })
    }

    pub fn send(&self, message: &[u8]) -> Result<usize, Error> {
        self.s.send_to(message, self.remote_addr)
    }

    pub fn receive(&self, buffer: &mut [u8]) -> Result<(usize, SocketAddr), Error> {
        self.s.recv_from(buffer)
    }

    pub fn local(&self) -> SocketAddr {
        self.local_addr
    }
    pub fn remote(&self) -> SocketAddr {
        self.remote_addr
    }
}
