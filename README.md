# prrt-rs


The implementation now acts as a functioning prototype.

Notable pending issues:
- fix DTLS
- variable length packet encoding
- proper error handling, including application feedback
- pacing, including adaptive `max_kp` platform constraint.
- proper integration and system tests (currently only eval)
- code quality improvements, especially around existing `.unwrap()`
- binary codes
- GF(2^16) encoding/decoding support

## Current Control setup
The `PIControl` is designed to satisfy the application erasure rate constrain globally. To make this more robust, we observe the loss behavior for source packets before and after coding. The erasure rate is determined by observing the loss rate before coding, which allows us to get more immediate feedback (`RTT/2`) compared to the end-to-end erasure rate, which is delayed roughly by `RTT/2 + application_delay_constraint`. `PIControl` applies a correction to the channel erasure rate, which is determined by (1) the difference between the end-to-end erasure rate and the exepcted erasure rate of the applied code (model error), and (2) the packet debt that tracks how far the e2e erasure rate is from the target erasure rate. The model error term is an Integral term that acts as a feed-forward correction to isolate the model error from the debt-driven control. The controller implements PI-control over debt, which is I-II (integral and double integral) control over erasure rate. This ensures the debt itself converges towards zero, not just the difference between the e2e erasure rate and target erasure rate. The channel erasure rate is a local exponential average with a reasonably aggressive `alpha=0.6` to properly act as a fast-respone, or proportional term of the current channel state. Overall the four terms are: local_channel_erasure_rate(P), model_error(I), packet_debt_proportional(P or I) and packet_debt_integral(I or II). `PIControl` currently steps once every `2 RTT`.

## Current coding configuration search
The current search algorithm is the novel Incremental search over IID erasure channels. It is a fully deterministic any-time search algorithm that integrates time- and compute-aware constraints. The algorithm works by finding the initial configuration with either k=1 or p=1 to find the base_config=(k_b, p_b, np_b). All subsequent steps increment either k if the current configuration is valid or p if it was invalid. We greedily construct np incrementally: every time a new parity packet is added to the configuration, it adds the parity to the lowest RI-increasing position in np. The search implements a highly efficient and optimal sub-routine based on the `RI=p/k` upper-bound. The full ARQ search is near-optimal, only limited by the greedy incremental np construction, up to the hard limit of allowed ARQ cycles of `5`. In practice, this should be sufficient for most real-world deadline-constrained applications. This limit can be adapted to fit the application environment if needed. The greedy np construction contains instructions on how to increase its optimality, altough it is likely not worth the computational overhead for marginal gains, especially compared to the underlying model error. The gains might be higher in high-loss environments. It is possible to further tune the search with heuristics to e.g. prefer larger k and longer cycles to possibly start adressing correlated losses that our IID model fails to capture, altough this might backfire. 

### Channel loss model assumption
A higher quality channel loss model (i.e. SGE over IID) will reduce the correction term introduced by the controller, and thus increase RI-efficiency. However the model must be computationally efficient to interpret, and derive high-quality coding configurations that exploit the observed loss pattern structure. The ideal solution involves the model selection problem over a computationaally-efficiently interpretable and diverse model set. For now, we will use the IID model assumption.

## Build options
Datapath features are mutually exclusive. Currently (4) planned:
- udp
    - simple udp socket
- dtls-udp
    - udp socket wrapped with openssl dtls 1.2
- prrt-udp (DEFAULT)
    - prrt running on top of plain udp
- prrt-dtls-udp
    - prrt running on top of dtls-udp

## Tracing
**IMPORTANT: When tracing is turned on, it consumes significant amounts of memory!!!!!**

the current default `TRACE_DURATION` is 480 seconds, which guarantees 8 minutes of tracing. This currently takes ~20-21GB of memory.
If your system does not support this, you must reduce the `TRACE_DURATION` in `src/constants.rs` accordingly, which will shorten the guaranteed trace time. If a trace buffer is full, it stops writing, which might truncate some plots if

### Dev-oneliner
```bash
# UDP, note features are for the main binary, it defines its own prrt features in `Cargo.toml`
cargo build --bin main --release --no-default-features --features=prrt-udp; sudo setcap 'cap_sys_nice=eip' ./target/release/main; sudo ./target/release/main
# DTLS, note features are for the main binary, it defines its own prrt features in `Cargo.toml`
cargo build --bin main --release --no-default-features --features=prrt-dtls; sudo setcap 'cap_sys_nice=eip' ./target/release/main; sudo ./target/release/main
```

### Building
```bash
# Run the main.rs, requires sudo due to `tc` commands.
cargo build --bin main --release --no-default-features --features=prrt-dtls; sudo ./target/release/main
cargo build --bin main --release --no-default-features --features=prrt-udp; time sudo ./target/release/main
# Run testbench1, currently a throughput test, needs capabilities to set thread priority.
cargo build --bin testbench1 --release --no-default-features --features=prrt-udp; sudo setcap 'cap_sys_nice=eip' ./target/release/testbench1; ./target/release/testbench1
```

```bash
# Use opt profile for long build times and marginal gains.
cargo build --profile opt --features=prrt-udp
cargo build --profile opt --features=prrt-dtls
```

## Environment variables
```bash
# Tell PRRT where to serialize traces to. requires `--features tracing` to be active
export PRRT_TRACE_DIR="traces"
```

## Features
TODO