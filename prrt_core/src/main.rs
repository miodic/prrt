use udp::Sock;

/// Debug, dev, manual test main (default)
fn main() {
    // Config
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    let message = "Hello World!";

    // Create Sockets
    let sender = match Sock::new(sender_addr, receiver_addr) {
        Ok(s) => s,
        Err(e) => panic!("Failed to create socket: {e}"),
    };
    let receiver = match Sock::new(receiver_addr, sender_addr) {
        Ok(s) => s,
        Err(e) => panic!("Failed to create socket: {e}"),
    };

    // Send message
    match sender.send(message.as_bytes()) {
        Ok(_) => println!("Send {:?}", message),
        Err(_) => todo!(),
    }

    // Receive message
    let buff = &mut [0u8; 1500];
    let (len, src_addr) = match receiver.receive(buff) {
        Ok(r) => r,
        Err(e) => panic!("Receive failed! {e}"),
    };

    // Print the result
    println!(
        "Received {:?} of {len} bytes from {src_addr}",
        String::from_utf8(buff.to_vec()[..len].to_vec()).unwrap()
    );
}
