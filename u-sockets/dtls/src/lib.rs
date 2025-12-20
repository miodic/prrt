/// Minimal version of https://github.com/simmons/tokio-dtls-example/blob/master/src/main.rs
use std::io::{Error, Read, Write};
use std::{io, net::SocketAddr};

use openssl::ssl::SslStream;
use openssl::{
    pkey::PKey,
    ssl::{SslAcceptor, SslConnector, SslMethod, SslVerifyMode},
    x509::X509,
};

use udp::Sock as UdpSock;

/// The certificate which the server will provide.
static SERVER_CERT: &[u8] = include_bytes!("server-cert.pem");
/// The private key used by the server.
static SERVER_KEY: &[u8] = include_bytes!("server-key.pem");

#[derive(Debug)]
pub struct Sock {
    ssl_stream: SslStream<UdpSock>,
}

/// Provision an `SslConnector` for clients.
fn ssl_connector() -> Result<SslConnector, io::Error> {
    let mut connector_builder = SslConnector::builder(SslMethod::dtls())?;
    // Disable certificate checking, since it's not practical to make users deal with public key
    // infrastructure just to see this example code work.
    // OMG DON'T EVER DO THIS IN PRODUCTION CODE!  CUT-AND-PASTE ENTHUSIASTS BE WARNED!
    // Certificate verification is critical to avoid man-in-the-middle attacks!
    connector_builder.set_verify(SslVerifyMode::NONE);
    println!("WARNING: Disabled certificate checking");
    let connector = connector_builder.build();
    Ok(connector)
}

/// Provision an `SslAcceptor` for servers.
fn ssl_acceptor(certificate: &[u8], private_key: &[u8]) -> Result<SslAcceptor, io::Error> {
    let mut acceptor_builder = SslAcceptor::mozilla_intermediate(SslMethod::dtls())?;
    acceptor_builder.set_certificate(X509::from_pem(certificate)?.as_ref())?;
    acceptor_builder.set_private_key(PKey::private_key_from_pem(private_key)?.as_ref())?;
    acceptor_builder.check_private_key()?;
    let acceptor = acceptor_builder.build();
    Ok(acceptor)
}

impl Sock {
    pub fn new_receiver(
        local_addr: SocketAddr,
        remote_addr: SocketAddr,
    ) -> Result<Self, io::Error> {
        let udp: UdpSock = UdpSock::new_receiver(local_addr, remote_addr)?;

        let acceptor = ssl_acceptor(SERVER_CERT, SERVER_KEY)?;

        let ssl_stream: SslStream<UdpSock> = match acceptor.accept(udp) {
            Ok(s) => s,
            Err(e) => panic!("{:?}", e),
        };
        //println!("Hello dtls recv Sock");
        Ok(Sock { ssl_stream })
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, io::Error> {
        let udp: UdpSock = UdpSock::new_sender(local_addr, remote_addr)?;

        let connector = ssl_connector()?;

        let ssl_stream: SslStream<UdpSock> =
            match connector.connect(remote_addr.to_string().as_str(), udp) {
                Ok(s) => s,
                Err(e) => panic!("{:?}", e),
            };
        //println!("Hello dtls send Sock");
        Ok(Sock { ssl_stream })
    }

    pub fn send(&mut self, message: &[u8]) -> Result<usize, Error> {
        self.ssl_stream.write(message)
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.ssl_stream.read(buffer)
    }
}
