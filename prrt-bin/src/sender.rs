use std::time::Duration;

#[cfg(all(
    any(feature = "prrt-udp", feature = "prrt-dtls"),
    not(any(feature = "udp", feature = "dtls"))
))]
use prrt::Sock;

#[cfg(feature = "udp")]
use udp::Sock;

#[cfg(feature = "dtls")]
use dtls::Sock;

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

    let message: Vec<u8> = sender.receive_with_timeout(Duration::from_secs(5)).unwrap();
    let len = message.len();
    println!(
        "Received {:?} of {len} bytes",
        String::from_utf8(message).unwrap()
    );
}
