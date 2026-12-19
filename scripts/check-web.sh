#!/usr/bin/env bash
# The browser check: builds the browser client, opens it in headless Chrome and passes
# only if it starts, draws frames and runs Luau with no error on the console.
#   bash scripts/check-web.sh [--dev]
#
# Needs the WASI SDK (scripts/wasm-env.sh), Node 22 or later, and Chrome with WebGPU:
# set CHROME to its path if it is not in a usual place. It is not part of check.sh,
# which runs on machines with neither a browser nor a graphics card; check.sh still
# builds the browser client's crate for WebAssembly when the WASI SDK is there.
# The screenshot and Chrome's throwaway profile go to <target>/web-check.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

chrome="${CHROME:-}"
if [[ -z "$chrome" ]]; then
    for candidate in \
        "/c/Program Files/Google/Chrome/Application/chrome.exe" \
        "/c/Program Files (x86)/Google/Chrome/Application/chrome.exe" \
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        "$(command -v google-chrome || true)" "$(command -v google-chrome-stable || true)" \
        "$(command -v chromium || true)" "$(command -v chromium-browser || true)"; do
        if [[ -n "$candidate" && -x "$candidate" ]]; then
            chrome="$candidate"
            break
        fi
    done
fi
if [[ -z "$chrome" ]]; then
    echo "check-web: no Chrome found; set CHROME to its path" >&2
    exit 1
fi

bash scripts/build-web.sh "$@"
node scripts/web-check.mjs "$target/web" "$target/web-check" "$chrome"

# The static scene from a pack: a client pack of the engine's assets and the Baseplate's
# view, written under the target folder. Skipped without the saved Baseplate, which is
# not in the repo; BASEPLATE names it if it is not in places/01-baseplate.
baseplate="${BASEPLATE:-places/01-baseplate/Baseplate.rbxl}"
if [[ -f "$baseplate" ]]; then
    cargo build -p placewright-cli
    rm -rf "$target/web-check/pack"
    "$target/debug/placewright-cli" pack "$target/web-check/pack" --side client --place "$baseplate" > /dev/null
    node scripts/web-check.mjs "$target/web" "$target/web-check" "$chrome" "$target/web-check/pack"
else
    echo "check-web: no Baseplate at $baseplate, skipping the check of the scene from a pack" >&2
fi
