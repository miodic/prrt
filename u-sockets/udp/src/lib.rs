use std::io::{Error, Read, Write};
use std::net::{SocketAddr, UdpSocket};

#[derive(Debug)]
pub struct Sock {
    s: UdpSocket,
}

impl Sock {
    fn new(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s: UdpSocket = UdpSocket::bind(local_addr)?;

        s.connect(remote_addr)?;

        s.set_nonblocking(true)
            .expect("Failed to set nonblocking on underlying UDP socket.");
        //s.set_read_timeout(Some(Duration::from_secs(1))).expect("Failed to set Read timeout on udp socket");

        Ok(Sock { s })
    }

    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        println!("Hello udp recv Sock");
        Self::new(local_addr, remote_addr)
    }
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        println!("Hello udp send Sock");
        Self::new(local_addr, remote_addr)
    }

    pub fn send(&self, message: &[u8]) -> Result<usize, Error> {
        self.s.send(message)
    }

    pub fn receive(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.s.recv(buffer)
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
