use std::{
    future::IntoFuture,
    io::{BufReader, Error},
    net::SocketAddr,
    sync::Arc,
};

use quinn::{
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
    Connection,
};
use rustls::pki_types::CertificateDer;
use rustls_pemfile;
use tokio::runtime::Runtime;

/// The certificate which the server will provide.
static SERVER_CERT: &'static [u8] = include_bytes!("server-cert.pem");
static SERVER_DER: &'static [u8] = include_bytes!("server-cert.der");
/// The private key used by the server.
static SERVER_KEY: &'static [u8] = include_bytes!("server-key.pem");

const ALPN_QUIC_HTTP: &[&[u8]] = &[b"h3"];

#[derive(Debug)]
pub struct Sock {
    connection: Connection,
    rt: Runtime,
}

impl Sock {
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let _guard = rt.enter();
        println!("Hello quic recv Sock");
        let certs = rustls_pemfile::certs(&mut BufReader::new(SERVER_CERT))
            .collect::<Result<Vec<_>, _>>()?;
        let private_key = rustls_pemfile::private_key(&mut BufReader::new(SERVER_KEY))?.unwrap();
        let mut config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, private_key)
            .expect("Could not create rustls config");

        config.alpn_protocols = ALPN_QUIC_HTTP.iter().map(|&x| x.into()).collect();

        let mut server_config = quinn::ServerConfig::with_crypto(Arc::new(
            QuicServerConfig::try_from(config)
                .expect("Failed to load rustls conf into quinn QuicServerConfig"),
        ));
        let transport_config = Arc::get_mut(&mut server_config.transport).unwrap();
        transport_config.max_concurrent_uni_streams(0_u8.into());

        let endpoint = rt.block_on(async { quinn::Endpoint::server(server_config, local_addr) })?;

        // wait for and accept first connection from remote_addr
        loop {
            match rt.block_on(endpoint.accept()) {
                Some(conn) => {
                    //if conn.remote_address() != remote_addr {
                    //    println!("INFO: rejected connection from {:?}", conn.remote_address());
                    //    conn.refuse();
                    //} else {
                    println!(
                        "INFO: accepting connection from {:?}",
                        conn.remote_address()
                    );
                    let connection = match rt.block_on(conn.into_future()) {
                        Ok(c) => c,
                        Err(e) => panic!("ERROR: failed to await conn: {e}"),
                    };

                    return Ok(Self { connection, rt });
                    //}
                }
                None => (),
            }
        }
    }
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let _guard = rt.enter();
        println!("Hello quic send Sock");
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(SERVER_DER))
            .expect("Failed to load server cert in client");

        let mut config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();

        config.alpn_protocols = ALPN_QUIC_HTTP.iter().map(|&x| x.into()).collect();

        let client_config = quinn::ClientConfig::new(Arc::new(
            QuicClientConfig::try_from(config)
                .expect("Failed to load rustls conf into quinn QuicServerConfig"),
        ));

        let mut endpoint = rt
            .block_on(async { quinn::Endpoint::client(local_addr) })
            .expect("Failed to block on enpoint");
        endpoint.set_default_client_config(client_config);

        let connection = rt
            .block_on(
                endpoint
                    .connect(remote_addr, "localhost")
                    .expect("Could not connect to remote 1"),
            )
            .expect("Could not connect to remote 2");

        Ok(Self { connection, rt })
    }

    pub fn send(&mut self, message: &[u8]) -> Result<usize, Error> {
        let msg_len = message.len();
        self.rt.block_on(async {
            self.connection
                .send_datagram(message.to_owned().into())
                .expect("ERROR: failed to send");
        });
        Ok(msg_len)
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        let r = self
            .rt
            .block_on(self.connection.read_datagram())
            .expect("Failed to receive");
        if r.len() > buffer.len() {
            panic!("Received message does not fit into buffer");
        } else {
            buffer[..r.len()].copy_from_slice(&r[..]);
            Ok(r.len())
        }
    }
}

impl Drop for Sock {
    fn drop(&mut self) {
        self.rt.block_on(async {
            self.connection.close(0u32.into(), b"shutdown");
        });
    }
}
