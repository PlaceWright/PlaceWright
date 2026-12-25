#!/usr/bin/env bash
# Source this before building anything that links Luau for the browser.
# Luau is C++; for wasm32-unknown-unknown it is compiled with the WASI SDK against the
# WASI preview 1 C runtime, with WebAssembly exceptions. See .claude/docs/spikes.md.
#
# Set WASI_SDK_PATH, or keep the SDK in tools/. A worktree with no tools/ of its own uses
# the main checkout's. Returns 1 if there is none.

_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The main checkout: where the folder of git's own that every worktree shares is.
_main="$(cd "$_root" && git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)"
_main="${_main%/.git}"
if [[ -z "${WASI_SDK_PATH:-}" ]]; then
    for _dir in "$_main"/tools/wasi-sdk-* "$_root"/tools/wasi-sdk-*; do
        [[ -d "$_dir" ]] && WASI_SDK_PATH="$_dir"
    done
fi
if [[ -z "${WASI_SDK_PATH:-}" || ! -d "$WASI_SDK_PATH" ]]; then
    echo "wasm-env: no WASI SDK found; set WASI_SDK_PATH" >&2
    return 1 2>/dev/null || exit 1
fi
# Native Windows tools need a Windows path, not a Git Bash one.
if command -v cygpath >/dev/null 2>&1; then
    WASI_SDK_PATH="$(cygpath -m "$WASI_SDK_PATH")"
fi
export WASI_SDK_PATH

_ext=""
[[ -f "$WASI_SDK_PATH/bin/clang.exe" ]] && _ext=".exe"
_lib="$WASI_SDK_PATH/share/wasi-sysroot/lib/wasm32-wasip1"

export CC_wasm32_unknown_unknown="$WASI_SDK_PATH/bin/clang$_ext"
export CXX_wasm32_unknown_unknown="$WASI_SDK_PATH/bin/clang++$_ext"
export AR_wasm32_unknown_unknown="$WASI_SDK_PATH/bin/llvm-ar$_ext"
export CXXSTDLIB_wasm32_unknown_unknown="c++"
export CFLAGS_wasm32_unknown_unknown="--target=wasm32-wasip1"
# mlua reads LUAU_CXXFLAGS for every target, so it is not exported here: a native build
# would get these flags too. Set LUAU_CXXFLAGS from this for wasm builds only.
export WASM_LUAU_CXXFLAGS="--target=wasm32-wasip1 -fexceptions -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false"
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-Lnative=$_lib/eh -Lnative=$_lib -lstatic=c++abi -lstatic=unwind -lstatic=wasi-emulated-process-clocks -lstatic=c"
unset _root _main _dir _ext _lib
