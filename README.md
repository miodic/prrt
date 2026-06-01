# prrt-rs Workspace

Check out `prrt/README.md` for more detailed information about the core PRRT library implementation.

## Workspace structure

- `coding/` contains the galois field GF(2^8) implementation and cauchy matrix for the erasure coding scheme in prrt.
- `lltc/` contains the Linux Localhost Traffic Control wrapper, which allows us to programatically put gilbert elliot model into localhost via `tc` commands. 
- `proc_macros/prrt_packet_header_macro` contains the packet header magic of prrt.
- `prrt/` contains the PRRT protocol implementation as a userspace library optimized for and targeting Linux.
- `prrt-bin/` contains demo/debug binaries that use the prrt, If you want to play with prrt, this is a quick way to get started (sender.rs,receiver.rs).
- `u-sockets/` contains UDP and DTLS-UDP socket implementations that are used in prrt.

## Pending issues
Notable pending issues:
- proper error handling, including application feedback
- pacing, including adaptive `max_kp` platform constraint (it is functional, but currently just hard-coded).
- proper integration and system tests (currently only eval)
    - i actually never came around testing if sequence number wrapping actually works or not, so this is kinda TBD :D
- code quality improvements, especially around existing `.unwrap()`
- binary codes
- GF(2^16) encoding/decoding support


## Build options
Datapath features are mutually exclusive. Currently (4) planned:
- udp WARNING: THIS IS CURRENTLY BROKEN
    - simple udp socket
- dtls-udp WARNING: THIS IS CURRENTLY BROKEN
    - udp socket wrapped with openssl dtls 1.2
- prrt-udp (DEFAULT)
    - prrt running on top of plain udp
- prrt-dtls
    - prrt running on top of dtls-udp

## Tracing
**IMPORTANT: When tracing is turned on, it consumes significant amounts of memory!!!!!**

the current default `TRACE_DURATION` is 240 seconds, which guarantees 4 minutes of tracing. This currently takes ~14GB of memory!! 
If your system does not support this, you must reduce the `TRACE_DURATION` in `prrt/src/constants.rs` accordingly, which will shorten the guaranteed trace time. If a trace buffer is full, it stops writing, which might truncate some plots

### How to run the binaries:
They are contained in prrt-bin
```bash
cargo build --bin main_linux --release; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/main_linux; ./target/release/main_linux
```

```bash
# UDP, note features are for the main binary, it defines its own prrt features in `Cargo.toml`
cargo build --bin main --release --no-default-features --features=prrt-udp; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/main; ./target/release/main
# DTLS, note features are for the main binary, it defines its own prrt features in `Cargo.toml`
cargo build --bin main --release --no-default-features --features=prrt-dtls; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/main; ./target/release/main

# testbench, 1450 byte packets, 1Gbps
cargo build --bin testbench1 --release --no-default-features --features=prrt-udp; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/testbench1; ./target/release/testbench1
cargo build --bin testbench1 --release --no-default-features --features=prrt-dtls; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/testbench1; ./target/release/testbench1

# run receiver then sender as separate processes:
cargo run --bin receiver --release --no-default-features --features=prrt-udp
cargo run --bin sender --release --no-default-features --features=prrt-udp

cargo run --bin receiver --release --no-default-features --features=prrt-dtls
cargo run --bin sender --release --no-default-features --features=prrt-dtls
```


```bash
# Use opt profile for long build times and marginal gains.
cargo build --bin testbench1 --profile opt --no-default-features --features=prrt-udp; sudo setcap 'cap_net_admin,cap_sys_nice=eip' ./target/release/testbench1; ./target/release/testbench1
```

