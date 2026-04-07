#!/usr/bin/env bash
set -e

# Always start from the python/ directory
cd "$(dirname "$0")"

# 1. Initialize `uv` env
if [ ! -d ".venv" ]; then
    echo "Creating virtual environment via uv..."
    uv venv .venv
fi

# 2. Activate
source .venv/bin/activate

# 3. Ensure maturin is installed
uv pip install maturin

# 4. Build extension. Defaults to prrt-udp, thread-pinning, and thread-priority if no argument is passed.
# See `python/src/Cargo.toml` for the avilable features, or check `prrt/Cargo.toml`
# Example with dtls: `./usage.sh "prrt-dtls,thread-pinning,thread-priority"`

FEATURES=${1:-prrt-udp}

echo "maturin develop --release --features $FEATURES"
maturin develop --release --features "$FEATURES"

# 5. Run it. If you dont want to use sudo, you can look into the prrt-rs-eval repository for an example (you need to give perms to the binary)
# Otherwise simply use sudo for a fast workaround.
echo "Running main.py..."
sudo "$(pwd)/.venv/bin/python" -B main.py