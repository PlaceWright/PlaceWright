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

# What the page makes of typing, over a client that only writes down what it is told.
node scripts/typing-check.mjs crates/browser/page "$target/web-check" "$chrome"

bash scripts/build-web.sh "$@"
node scripts/web-check.mjs "$target/web" "$target/web-check" "$chrome"

# A place's static scene from a pack: a client pack of the engine's assets and the place's
# view, written under the target folder. A limit, if given, is how many milliseconds after
# the client started its first whole frame may come.
check_scene() { # <pack folder's name> <place> [<limit>]
    local pack="$target/web-check/$1"
    if [[ ! -f "$2" ]]; then
        echo "check-web: no place at $2, skipping the check of its scene from a pack" >&2
        return
    fi
    rm -rf "$pack"
    "$target/debug/placewright-cli" pack "$pack" --side client --place "$2" > /dev/null
    node scripts/web-check.mjs "$target/web" "$target/web-check" "$chrome" "$pack" ${3:+"$3"}
}

# The Baseplate is the fixture, or the file BASEPLATE names. Then the two places whose
# pictures take most to get ready: every material's pattern, and terrain.
cargo build -p placewright-cli
places=fixtures/places
check_scene pack "${BASEPLATE:-$places/01-baseplate/Baseplate.rbxlx}"
check_scene pack-patterned "$places/03-physics/01-drop-by-material.rbxlx" 1800
check_scene pack-terrain "$places/04-terrain/Terrain.rbxlx" 1800
