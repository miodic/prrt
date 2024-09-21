use std::io::{Error, Read, Write};
use std::net::{SocketAddr, UdpSocket};

#[derive(Debug)]
pub struct Sock {
    s: UdpSocket,
    remote_addr: SocketAddr,
    local_addr: SocketAddr,
}

impl Sock {
    fn new(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s: UdpSocket = UdpSocket::bind(local_addr)?;
        s.connect(remote_addr)?;

        Ok(Sock {
            s,
            remote_addr,
            local_addr,
        })
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        Self::new(local_addr, remote_addr)
    }
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        Self::new(local_addr, remote_addr)
    }

    pub fn send(&mut self, message: &[u8]) -> Result<usize, Error> {
        self.s.send(message)
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.s.recv(buffer)
    }

    pub fn local(&self) -> SocketAddr {
        self.local_addr
    }
    pub fn remote(&self) -> SocketAddr {
        self.remote_addr
    }
}

impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.receive(buf)
    }
}

impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.send(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
