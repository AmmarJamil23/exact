#!/bin/bash
# Prepare offline inputs for an Exact 2 iOS simulator build.
set -euo pipefail
cd "$EXACT"
cargo fetch --locked
installer=vendor/ibex/crates/hermes-lean-sys-installer/Cargo.toml
for target in aarch64-apple-darwin aarch64-apple-ios-sim; do
  cargo run --locked --manifest-path "$installer" -- --target "$target"
done
