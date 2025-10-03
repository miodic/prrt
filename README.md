# prrt-rs


## Requirements



## Build options

Datapath features are mutually exclusive. Currently (8) planned:
- udp
    - simple udp socket
- XDP
    - kernel fast path
- dtls-udp
    - udp socket wrapped with openssl dtls 1.2
- dtls-XDP
    - kernel fast path
- prrt-udp (DEFAULT)
    - prrt running on top of plain udp
- prrt-dtls-udp
    - prrt running on top of dtls-udp
- prrt-XDP
    - prrt running on top of XDP
- prrt-dtls-XDP
    - prrt running on top of dtls-XDP


```bash
# Run the main.rs, requires sudo due to `tc` commands.
cargo build --bin main --release --no-default-features --features=prrt-dtls; sudo ./target/release/main
cargo build --bin main --release --no-default-features --features=prrt-udp; time sudo ./target/release/main
# Run testbench1, currently a throughput test, needs capabilities to set thread priority.
cargo build --bin testbench1 --release --no-default-features --features=prrt-udp; sudo setcap 'cap_sys_nice=eip' ./target/release/testbench1; ./target/release/testbench1
```

```bash
# Normal release build, uses native cpu optimizations
cargo build --release #  prrt-udp is the default feature
cargo build --release --no-default-features --features=udp
cargo build --release --no-default-features --features=dtls
cargo build --release --no-default-features --features=prrt-udp
cargo build --release --no-default-features --features=prrt-dtls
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






# Alternative Search Ideas
Optimized receiver search utilizing true loss sequence

sender needs to transfer application constraints + one way delay to receiver.

Receiver maintains true loss sequence
and uses a magical datastructure to maintain all loss distributions of size 1<=n<=255 
    (Rolling window approach ~ 255 constant time)

To find a new schedule:

# Maybe compute max n
for n in 1..=max_n:
    ld_n = loss_dist[n]
    (overshoot, k) = find_k_statisfying_app_loss_constraint(ld_n, loss_target)
    # k is the index of the loss distribution who's cumulative probability is >= loss_target.
    # Filter out invalid configs
    # Rank k by overshoot, the smallest overshoot remaining is the optimal k.

# Alternative Model ideas
use gaussian mixture model, 4+ gaussians, iterative fitting, 2 paramter per gaussian -> weighted sum.