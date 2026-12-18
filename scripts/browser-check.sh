#!/usr/bin/env bash
# Checks the browser's side of joining in headless Chrome: a coordinator with
# its game servers, joined over WebTransport. Opt-in, since it needs Chrome;
# set PLACEWRIGHT_CHROME if Chrome is not in a usual place.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p placewright-server
cargo nextest run -p placewright-server --test browser --run-ignored only --no-capture
