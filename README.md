# prrt-rs


## Requirements



## Build options

Underlying socket features are mutually exclusive. Currently there are six:
- udp
    - Simple udp socket
- dtls
    - udp socket wrapped with openssl dtls 1.2
- quic
    - unreliable, unordered quic datagram socket
- prrt-udp (DEFAULT)
    - prrt running on top of plain udp
- prrt-dtls
    - prrt running on top of dtls-udp
- prrt-quic
    - prrt running on top of quic

```bash
# Run the main.rs, requires sudo due to `tc` commands.
cargo build --bin main --release --no-default-features --features=prrt-dtls; sudo ./target/release/main
cargo build --bin main --release --no-default-features --features=prrt-udp; time sudo ./target/release/main
```

```bash
# Normal release build, uses native cpu optimizations
cargo build --release #  prrt-udp is the default feature
cargo build --release --no-default-features --features=udp
cargo build --release --no-default-features --features=dtls
cargo build --release --no-default-features --features=quic
cargo build --release --no-default-features --features=prrt-udp
cargo build --release --no-default-features --features=prrt-dtls
cargo build --release --no-default-features --features=prrt-quic
```

```bash
# Fastest build, maximize runtime performance at cost of compile time and debuggability 
cargo build --profile opt --features=prrt-udp
cargo build --profile opt --features=prrt-dtls
```

```bash
# run with
cargo build --release --features=prrt-dtls
./target/release/main
```

## WASM
prrt-bin can run prrt in the browser over QUIC. You can compile the demo like this:

### Requirements
```bash
# Add build target, rustup version:
rustup target add wasm32-unknown-unknown
# Experimental (TODO: test?)
#rustup target add wasm64-unknown-unknown

# get wasm-pack
cargo install wasm-pack
export PATH="$HOME/.cargo/bin:$PATH" # or add to .bashrc or equivalent
```
### Run the Webserver
```bash
cd prrt-bin
wasm-pack build --target web --features=prrt-webtransport --no-default-features
cargo run --release --bin webserver --features=web-server --no-default-features
```