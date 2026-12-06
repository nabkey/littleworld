#!/bin/sh
# Format, architecture, lint and test the whole workspace.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
python3 -B scripts/arch_check.py
python3 -B scripts/size_check.py
python3 -B scripts/obs_contract_check.py
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --quiet
cargo clippy -p tank-viewer --target wasm32-unknown-unknown -- -D warnings
cargo clippy -p tank-lab --target wasm32-unknown-unknown -- -D warnings
