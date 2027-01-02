#!/usr/bin/env bash
# Plays a place in the browser: bash scripts/play-web.sh <place> [--dev] [--port N] [--no-open] [--no-serve]
#
# Builds the browser client and a client pack of the engine's assets, starts a server
# for the place on this machine that also serves the page, and opens the page in the
# default browser, which needs WebGPU. The server runs until Ctrl+C. --dev builds the
# debug client, which builds sooner and runs slower. The port is 8080 unless given.
# --no-open leaves the browser alone and prints the address. --no-serve only builds,
# for `cargo web`, which starts the server itself so that Ctrl+C reaches it.
#
# Needs what scripts/build-web.sh needs: the WASI SDK and the `wasm-bindgen` tool.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

place=""
port=8080
open=1
serve=1
build=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        --dev) build+=(--dev) ;;
        --port) port="$2"; shift ;;
        --no-open) open=0 ;;
        --no-serve) serve=0 ;;
        *) place="$1" ;;
    esac
    shift
done
if [[ -z "$place" ]]; then
    echo "usage: bash scripts/play-web.sh <place> [--dev] [--port N] [--no-open]" >&2
    exit 2
fi

bash scripts/build-web.sh ${build[@]+"${build[@]}"}
source scripts/commit.sh
cargo build --release -p placewright-server -p placewright-cli
rm -rf "$target/web/pack"
"$target/release/placewright-cli" pack "$target/web/pack" --side client > /dev/null

[[ "$serve" == 1 ]] || exit 0

# Opens the page once the server answers, while the server keeps the terminal.
url="http://localhost:$port/"
(
    for _ in $(seq 1 240); do
        if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
            echo "play-web: $url" >&2
            if [[ "$open" == 0 ]]; then exit 0; fi
            if command -v cmd >/dev/null 2>&1; then cmd //c start "" "$url"
            elif command -v open >/dev/null 2>&1; then open "$url"
            else xdg-open "$url"; fi
            exit 0
        fi
        sleep 0.5
    done
    echo "play-web: the server did not answer; open $url by hand" >&2
) &

exec "$target/release/placewright-server" run "$place" --plain-http \
    --listen "127.0.0.1:$port" --web-root "$target/web"
