// To enable syntax highlighting, default "prrt-quic" feature
#[cfg(feature = "prrt-webtransport")]
mod cfg_wrapper {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console)]
        fn log(s: &str);
    }

    // This is a prrt-quic Sock.
    use prrt::Sock;

    #[wasm_bindgen]
    pub fn main() {
        let sender_addr = "127.0.0.1:4820".parse().unwrap();
        let receiver_addr = "127.0.0.1:4821".parse().unwrap();

        let message = "Hello World!";
        let packets = 100;

        let mut sender = match Sock::new_sender(sender_addr, receiver_addr) {
            Ok(s) => s,
            Err(e) => panic!("Failed to create socket: {e}"),
        };

        for i in 0..packets {
            match sender.send(message.as_bytes()) {
                Ok(_) => println!("Send {i:04}: {message}",),
                Err(_) => todo!(),
            }
        }

        //log(format!("{:?}", sender).as_str());
    }
}
