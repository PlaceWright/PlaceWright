#!/usr/bin/env bash
# Sets a machine up for working on PlaceWright, and says what is missing. Run it once on a
# new machine: bash scripts/dev-setup.sh [worktrees]
#
# It installs cargo-nextest and sccache with cargo, tells cargo to compile through sccache
# for this user, adds the browser target, and fills the worktree pool (2 unless said; 0
# for none). It changes nothing else, and running it again is harmless.
set -euo pipefail
cd "$(dirname "$0")/.."

missing=0
say() { echo "dev-setup: $*"; }

command -v cargo >/dev/null || { say "cargo is missing: install Rust from https://rustup.rs"; exit 1; }

if ! cargo nextest --version >/dev/null 2>&1; then
    say "installing cargo-nextest"
    cargo install cargo-nextest --locked
fi

# sccache keeps what was compiled, by its inputs, for every checkout on the machine: a new
# worktree then takes its dependencies from the cache.
if ! command -v sccache >/dev/null; then
    say "installing sccache"
    cargo install sccache --locked
fi
CONFIG="${CARGO_HOME:-$HOME/.cargo}/config.toml"
if grep -qs 'rustc-wrapper' "$CONFIG" || [[ -n "${RUSTC_WRAPPER:-}" ]]; then
    say "cargo already has a compiler wrapper"
else
    printf '\n[build]\nrustc-wrapper = "sccache"\n' >>"$CONFIG"
    say "cargo now compiles through sccache ($CONFIG)"
fi

rustup target add wasm32-unknown-unknown >/dev/null

if ! bash -c 'source scripts/wasm-env.sh' 2>/dev/null; then
    say "the WASI SDK is missing: the browser build of the script crate is skipped. See .claude/docs/spikes.md"
    missing=1
fi
command -v node >/dev/null || { say "node is missing: the relay's tests, the VS Code extension and the browser checks need it"; missing=1; }
command -v ffmpeg >/dev/null || { say "ffmpeg is missing: videos that are not WebM cannot be packed"; missing=1; }
if ! android="$(bash scripts/android-tools.sh)"; then
    say "for the Android app, which is optional:"
    echo "$android"
    missing=1
elif [[ ! -d "$(rustc --print target-libdir --target aarch64-linux-android)" ]]; then
    say "for the Android app, which is optional: rustup target add aarch64-linux-android"
    missing=1
fi

count="${1:-2}"
if [[ "$count" != 0 ]]; then
    bash scripts/worktree-pool.sh fill "$count"
fi

[[ "$missing" == 0 ]] && say "ready" || say "ready, but for what is listed above"
