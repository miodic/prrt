# prrt-rs


## Build options

Underlying socket features are mutually exclusive. Currently there are two:
- udp
    - Simple udp socket
- dtls
    - udp socket wrapped with openssl dtls 1.2
- prrt-udp (DEFAULT)
    - prrt running on top of plain udp
- prrt-dtls
    - prrt running on top of dtls-udp

```bash
# Normal release build, uses native cpu optimizations
cargo build --release #  prrt-udp is the default feature
cargo build --release --features=udp
cargo build --release --features=dtls
cargo build --release --features=prrt-udp
cargo build --release --features=prrt-dtls
```

```bash
# Fastest build, maximize runtime performance at cost of compile time and debuggability 
cargo build --profile opt --features=prrt-udp
cargo build --profile opt --features=prrt-udp
```

```bash
# run with
cargo build --release --features=prrt-dtls
./target/opt/main
```