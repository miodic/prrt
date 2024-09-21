# prrt-rs


## Build options

Underlying socket features are mutually exclusive. Currently there are two:
- udp
    - Simple udp socket
- dtls
    - udp socket wrapped with openssl dtls 1.2

```bash
# Normal release build, uses native cpu optimizations
cargo build --release #  udp is the default feature
cargo build --release --features=udp
cargo build --release --features=dtls
```

```bash
# Fastest build, maximize runtime performance at cost of compile time and debuggability 
cargo build --profile opt --features=udp
cargo build --profile opt --features=dtls
# run with
cargo build --release --features=dtls

./target/opt/main
```