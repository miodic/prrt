# Rust PRRT reference implementation

For a workspace overview, see `../README.md`

## Crate Organization

The library uses 6 threads with UDP and 7 with DTLS.  
Source Packets traverses the threads in the following order:
- Sender side
    1. controller.rs
    2. sender.rs
    3. (dtls.rs, only with prrt-dtls feature enabled)
    4. encoder.rs (optional parity generation)

- Receiver side
    1. (dtls.rs only with prrt-dtls feature enabled)
    2. receiver.rs
    3. receive_store.rs
    4. decoder.rs (optional packet reconstruction)

The threads are polling, with `src/constant.rs PRRT_TICK_DURATION_MICROS` defaulting to `50us`. This relies on linux `hrtimer` thread-wakeup precision.

Threads are connected via bounded SPSC `rtrb` channels, meaning the system can drop packets if the sender application sends too quickly, or the underlying operating system delays thread wakeups.

## Library Interface

The library exposes its interface, first one needs to create a PRRT `Sock`
- new_sender
- new_receiver
afterwards, one can call the following functions on the `Sock` instance.
- update_constraints
- send
- receive_with_timeout
- close

for more details check out `src/lib.rs`

## underlying sockets

IMPORTANT: only one of these can be active at a time:
- prrt-udp
- prrt-dtls

## Configurable Protocol Internals
We allow changing the sequence number bit width. currently we support two main "profiles" with the two mutually exclusive features
- profile-default = ["seq24"]
- profile-efficient = ["seq16"]

Note that the protocol trades memory efficency for computational efficiency. For example, the sequence number stores are implemented as plain bit-arrays and consume
- 16 bit Seqn = 8   KiB
- 24 bit Seqn = 2   MiB
- 32 bit Seqn = 512 MiB

The motivation behind this is that the overall memory cost is dominated by the packet stores anyways, if this is not the case for you, then you should reduce the Seqn bits.

## Tracing

Requires the `tracing` feature.
Every thread has a set of events, which will be written into pre-allocated buffers.  
The buffer sizes can be controlled in `src/constants.rs` by modifying `TRACE_DURATION`, which currently defaults to 240 seconds, requiring ~14GB of memory.  
Once the buffers are full, new data will be dropped.  
The data is transfered from the protocol threads to the main thread when joining, and then written to disk to either where the environment variable `PRRT_TRACE_DIR` points to or to `traces/` by default.


## Environment variables
```bash
# Tell PRRT where to serialize traces to. requires `--features tracing` to be active
export PRRT_TRACE_DIR="traces"
```