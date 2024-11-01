use std::{io::Error, net::SocketAddr};

#[cfg(all(
    not(feature = "dtls"),
    not(feature = "quic"),
    not(feature = "webtransport")
))]
use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
use dtls::Sock as UnderlyingSock;

#[cfg(feature = "quic")]
use quic::Sock as UnderlyingSock;

#[cfg(feature = "webtransport")]
use webtransport::Sock as UnderlyingSock;

#[derive(Debug)]
pub struct Sock {
    s: UnderlyingSock,
}

impl Sock {
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_receiver(local_addr, remote_addr)?;

        println!("Hello prrt recv Sock");
        Ok(Self { s })
    }
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let s = UnderlyingSock::new_sender(local_addr, remote_addr)?;

        println!("Hello prrt send Sock");
        Ok(Self { s })
    }

    pub fn send(&mut self, message: &[u8]) -> Result<usize, Error> {
        self.s.send(message)
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.s.receive(buffer)
    }
}
