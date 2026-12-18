#!/usr/bin/env bash
# Builds the loader library for wasm32-unknown-unknown and runs it under Node.
# zstd-sys (a dependency of rbx_binary) compiles C, so it needs a clang that
# can target wasm: the WASI SDK in ../tools is used for that.
set -euo pipefail
cd "$(dirname "$0")"
SDK="$(cd ../tools/wasi-sdk-*/bin && pwd -W 2>/dev/null || pwd)"
export CC_wasm32_unknown_unknown="$SDK/clang.exe"
export AR_wasm32_unknown_unknown="$SDK/llvm-ar.exe"
cargo build --release --lib --target wasm32-unknown-unknown
ls -l target/wasm32-unknown-unknown/release/placeload.wasm
# wasm-bindgen CLI must match the wasm-bindgen version in Cargo.lock (0.2.130).
WB="${WASM_BINDGEN:-wasm-bindgen}"
"$WB" --target nodejs --out-dir pkg target/wasm32-unknown-unknown/release/placeload.wasm
ls -l pkg/placeload_bg.wasm
node test-node.mjs ../../places/01-baseplate/Baseplate.rbxl ../../places/01-baseplate/Baseplate.rbxlx
