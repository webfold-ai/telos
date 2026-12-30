#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
: "${CARGO:=cargo}"
: "${WASM_BINDGEN:=wasm-bindgen}"
"$CARGO" build --release --target wasm32-unknown-unknown --locked
mkdir -p dist/pkg
"$WASM_BINDGEN" --target web --out-dir dist/pkg --out-name telos_gate_worker \
  target/wasm32-unknown-unknown/release/telos_gate_worker.wasm
