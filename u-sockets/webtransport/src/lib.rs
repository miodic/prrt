use js_sys::{Array, Uint8Array};
use std::{io::Error, net::SocketAddr};
use wasm_bindgen::prelude::*;
use web_sys::WebTransport;

use web_sys::{
    WebTransportCloseInfo, WebTransportCongestionControl, WebTransportHash, WebTransportOptions,
};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn log(s: &str);

    #[wasm_bindgen(js_namespace = console, js_name = log)]
    fn log_array(a: Array);
}

#[derive(Debug)]
pub struct Sock {
    s: String,
}

impl Sock {
    pub fn new_receiver(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        log("Hello webtransport recv Sock");
        log(remote_addr.to_string().as_str());

        //let inner = WebTransport::new(remote_addr.to_string().as_str()).expect("Fauled to create WT");

        Ok(Self { s: "a".to_string() })
    }
    pub fn new_sender(local_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, Error> {
        log("Hello webtransport send Sock");
        log(remote_addr.to_string().as_str());

        let hash = WebTransportHash::new();
        hash.set_algorithm("sha-256");
        let cert_hash = include_bytes!("server-cert.der.sha256");
        let cert_hash_obj = Uint8Array::new(&JsValue::from(cert_hash.len() as u32));
        cert_hash_obj.copy_from(cert_hash);
        hash.set_value(&cert_hash_obj.into());

        let hashes = js_sys::Array::new();
        hashes.push(&hash);

        let options = WebTransportOptions::new();
        options.set_server_certificate_hashes(&hashes);
        log_array(options.get_server_certificate_hashes().unwrap());

        let inner = WebTransport::new_with_options("https://127.0.0.1:4821", &options)
            .expect("Failed to create WT");

        Ok(Self { s: "b".to_string() })
    }

    pub fn send(&mut self, message: &[u8]) -> Result<usize, Error> {
        log(format!("Send from WASM, {:?}", message).as_str());
        Ok(0)
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        log("Receive from WASM");
        Ok(0)
    }
}
