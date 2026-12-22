#!/usr/bin/env bash
# Builds the plugin into dist/franchise-organizer.wasm. rustup installs the pinned toolchain and the wasm32-wasip2 target.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release --target wasm32-wasip2 -p franchise-organizer
mkdir -p dist
cp target/wasm32-wasip2/release/franchise_organizer.wasm dist/franchise-organizer.wasm
echo "dist/franchise-organizer.wasm ($(du -h dist/franchise-organizer.wasm | cut -f1))"
