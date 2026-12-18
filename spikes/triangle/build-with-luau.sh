#!/usr/bin/env bash
# Builds the triangle with Luau linked into the same module. Flags follow mlua's public docs/wasm32.md:
# Rust targets wasm32-unknown-unknown, the Luau C++ is compiled with WASI SDK against
# the wasip1 C runtime, with standard Wasm exceptions.
set -euo pipefail
cd "$(dirname "$0")"
SDK="$(cd ../tools/wasi-sdk-34.0-x86_64-windows && pwd -W 2>/dev/null || pwd)"
LIB="$SDK/share/wasi-sysroot/lib/wasm32-wasip1"
export CC_wasm32_unknown_unknown="$SDK/bin/clang.exe"
export CXX_wasm32_unknown_unknown="$SDK/bin/clang++.exe"
export AR_wasm32_unknown_unknown="$SDK/bin/llvm-ar.exe"
export CXXSTDLIB_wasm32_unknown_unknown="c++"
export CFLAGS_wasm32_unknown_unknown="--target=wasm32-wasip1"
export LUAU_CXXFLAGS="--target=wasm32-wasip1 -fexceptions -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false"
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-Lnative=$LIB/eh -Lnative=$LIB -lstatic=c++abi -lstatic=unwind -lstatic=wasi-emulated-process-clocks -lstatic=c"
cargo build --lib --target wasm32-unknown-unknown --release --features luau
"$(ls "${LOCALAPPDATA//\\//}"/.wasm-pack/wasm-bindgen-*/wasm-bindgen.exe | tail -1)" --target web --out-dir pkg-luau target/wasm32-unknown-unknown/release/triangle.wasm && ls -la pkg-luau/*.wasm
