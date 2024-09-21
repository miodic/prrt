use udp::Sock;

/// Debug, dev, manual test main (default)
fn main() {
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    let packets = 100;

    let receiver = match Sock::new(receiver_addr, sender_addr) {
        Ok(s) => s,
        Err(e) => panic!("Failed to create socket: {e}"),
    };

    for i in 0..packets {
        let buff = &mut [0u8; 1500];
        let (len, src_addr) = match receiver.receive(buff) {
            Ok(r) => r,
            Err(e) => panic!("Receive failed! {e}"),
        };
        println!(
            "Received {i:04} {:?} of {len} bytes from {src_addr}",
            String::from_utf8(buff.to_vec()[..len].to_vec()).unwrap()
        );
    }
}
