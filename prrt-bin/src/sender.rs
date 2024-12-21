use std::time::Duration;

#[cfg(all(
    any(feature = "prrt-udp", feature = "prrt-dtls", feature = "prrt-quic"),
    not(any(feature = "udp", feature = "dtls", feature = "quic"))
))]
use prrt::Sock;

#[cfg(feature = "udp")]
use udp::Sock;

#[cfg(feature = "dtls")]
use dtls::Sock;

#[cfg(feature = "quic")]
use quic::Sock;

fn main() {
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    let message = "Hello World!";
    let packets = 100;

    let mut sender =
        match Sock::new_sender(sender_addr, receiver_addr, 0.001, Duration::from_millis(20)) {
            Ok(s) => s,
            Err(e) => panic!("Failed to create socket: {e}"),
        };

    for i in 0..packets {
        match sender.send(message.as_bytes().to_vec()) {
            Ok(_) => println!("Send {i:04}: {message}",),
            Err(_) => todo!(),
        }
    }

    let buff = &mut [0u8; 1500];
    let len = match sender.receive(buff) {
        Ok(r) => r,
        Err(e) => panic!("Receive failed! {e}"),
    };
    println!(
        "Received {:?} of {len} bytes",
        String::from_utf8(buff.to_vec()[..len].to_vec()).unwrap()
    );
}
