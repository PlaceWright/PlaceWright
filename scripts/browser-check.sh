#!/usr/bin/env bash
# The browser checks of joining, in headless Chrome against a coordinator started with
# `run`: plain JavaScript that joins over WebTransport, and the browser client itself
# completing a ticketed join. Opt-in, since they need Chrome and, for the client, the
# WASI SDK (scripts/wasm-env.sh); PLACEWRIGHT_CHROME names Chrome if it is not in a
# usual place.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

bash scripts/build-web.sh
cargo build -p placewright-server
web="$(cd "$target/web" && pwd)"
# Native Windows tools need a Windows path, not a Git Bash one.
command -v cygpath >/dev/null 2>&1 && web="$(cygpath -m "$web")"
PLACEWRIGHT_WEB="$web" cargo nextest run -p placewright-server --test browser --run-ignored only \
    --no-capture
