use std::fs::{File, OpenOptions};
/// Minimal version of https://github.com/simmons/tokio-dtls-example/blob/master/src/main.rs
use std::io::{Error, Read, Write};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use std::{io, net::SocketAddr};

use openssl::{
    pkey::PKey,
    ssl::{HandshakeError, SslAcceptor, SslConnector, SslMethod, SslStream, SslVerifyMode},
    x509::X509,
};

use udp::Sock as UdpSock;
static KEYLOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();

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
    eprintln!("WARNING: Disabled certificate checking");
    // This will dump the session keys for Wireshark
    connector_builder.set_keylog_callback(keylog_callback);
    eprintln!("WARNING: Dumping DTLS session keys");
    // Force RSA for wireshark decryption
    connector_builder.set_cipher_list("RSA").unwrap();

    let connector = connector_builder.build();
    Ok(connector)
}

/// Provision an `SslAcceptor` for servers.
fn ssl_acceptor(certificate: &[u8], private_key: &[u8]) -> Result<SslAcceptor, io::Error> {
    let mut acceptor_builder = SslAcceptor::mozilla_intermediate(SslMethod::dtls())?;
    acceptor_builder.set_certificate(X509::from_pem(certificate)?.as_ref())?;
    acceptor_builder.set_private_key(PKey::private_key_from_pem(private_key)?.as_ref())?;
    acceptor_builder.check_private_key()?;
    acceptor_builder.set_keylog_callback(keylog_callback);
    eprintln!("WARNING: Dumping DTLS session keys");
    acceptor_builder.set_cipher_list("RSA").unwrap();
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
            Err(HandshakeError::WouldBlock(mut mid_handshake)) => loop {
                match mid_handshake.handshake() {
                    Ok(s) => break s,
                    Err(HandshakeError::WouldBlock(s)) => {
                        mid_handshake = s;
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => panic!("DTLS Inner Accept Error: {:?}", e),
                }
            },
            Err(e) => panic!("DTLS Accept Error: {:?}", e),
        };
        //println!("Hello dtls recv Sock");
        Ok(Sock { ssl_stream })
    }

    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, io::Error> {
        let udp: UdpSock = UdpSock::new_sender(local_addr, remote_addr)?;

        let connector = ssl_connector()?;

        let ssl_stream = match connector.connect(remote_addr.to_string().as_str(), udp) {
            Ok(s) => s,
            Err(HandshakeError::WouldBlock(mut mid_handshake)) => loop {
                match mid_handshake.handshake() {
                    Ok(s) => break s,
                    Err(HandshakeError::WouldBlock(s)) => {
                        mid_handshake = s;
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => panic!("DTLS Inner Connect Error: {:?}", e),
                }
            },
            Err(e) => panic!("DTLS Connect Error: {:?}", e),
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

fn init_keylog_file() -> &'static Mutex<File> {
    KEYLOG_FILE.get_or_init(|| {
        let filename = "dtls_keys.dump".to_string();
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(filename)
            .expect("failed to open dtls keylog file");

        Mutex::new(file)
    })
}
fn keylog_callback(_ssl: &openssl::ssl::SslRef, line: &str) {
    let mutex = init_keylog_file();
    if let Ok(mut file) = mutex.lock() {
        // One line per key, newline is required by Wireshark
        let _ = file.write_all(line.as_bytes());
        let _ = file.write_all(b"\n");
        let _ = file.flush();
    }
}
