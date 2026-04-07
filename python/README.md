# PRRT Python Bindings

This directory contains a PoC version of Python bindings for the Rust implementation of PRRT-rs. The bindings are built using `PyO3` and `Maturin`. `main.py` implements a simplified version of `prrt-bin/src/main.rs`, utilizing the bindings defined in `python/src/lib.rs` to call `prrt/src/lib.rs`. `main.py` does not include the localhost loss emulation of `lltc` by default.

PRRT-rs implements an adaptive hybrid-ARQ erasure coding scheme that adjusts its coding parameters based on the network conditions it observes. You currently cannot hard-code the schedule, unless you manually override the coding configuration search used in e.g. `prrt/src/controller.rs`.

## Requirements

- PRRT-rs requires Linux. PRRT-rs benefits from Linux RT capabilities, making 6.12 (mainline fully merged PREEMPT_RT) the officially recommended version, altough it will run on older versions.
- I used `python 3.13.11`, altough it should work with other versions as well.
- `usage.sh` uses `uv` altough you can adapt this to any python package manager you prefer.

## High-Level Overview

This package provides python bindings for `prrt-rs/prrt::Sock` via the **Sock** Object. It also contains commented-out wrapper for `lltc` that can be manually uncommented if needed. `lltc` wraps linux `tc` to programatically induce delays and losses for the `lo` device.

`main.py` is a small example on how to use the python bindings. It creates a receiver thread, and then sends packets to the receiver.  
You can simplify this threading, including `py.detach` in lib.rs if you separate the `main.py` into `sender.py` and `receiver.py`.

## How to Run
```bash
usage.sh
```

This uses sudo for convenience, you may look into the `prrt-rs-eval` repository to see how you can give e.g. main.py the sufficient permissions to run it without sudo in certain configurations (thread-pinning, thread-priority).

```bash
source .venv/bin/activate
maturin develop --release --features "prrt-udp"
# needs no root
.venv/bin/python main.py

# needs root OR access to relevant perms.
maturin develop --release --features "prrt-udp,thread-pinning,thread-priority"
sudo .venv/bin/python -B main.py

# You can also run this over dtls, it also dumps the keys for you. This is for demo purposes only.
maturin develop --release --features "prrt-dtls"
sudo .venv/bin/python -B main.py
```

