#[cfg(feature = "dtls")]
use dtls::Sock;

#[cfg(not(feature = "dtls"))]
use udp::Sock;

/// Debug, dev, manual test main (default)
fn main() {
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
}
