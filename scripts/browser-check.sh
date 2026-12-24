#!/usr/bin/env bash
# The browser checks of joining, in headless Chrome against a coordinator started with
# `run`: plain JavaScript that joins over WebTransport, and the browser client itself
# completing a ticketed join, drawing with images from a client pack and leaving, and
# the mixed session: the browser client and a native client on one game server, the
# browser player walking, jumping and turning its camera by DevTools input events.
# One check plays a small place by touch and by gamepad, one is teleported between the
# places of a game, and one watches the pointer.
# Opt-in, since they need Chrome and, for the client, the WASI SDK
# (scripts/wasm-env.sh); PLACEWRIGHT_CHROME names Chrome if it is not in a usual place.
# The game server runs the Baseplate fixture in fixtures/places/01-baseplate, or the
# file BASEPLATE names, and a small place of its own otherwise; the mixed session needs
# the Baseplate and is skipped without it. It also needs Node 22 or later. The client's
# screenshot is <target>/tmp/browser/client/browser-client.png, and the mixed session's
# <target>/tmp/browser/mixed/page/mixed-session.png.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

# Native Windows tools need a Windows path, not a Git Bash one.
native() {
    local path
    path="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
    if command -v cygpath >/dev/null 2>&1; then cygpath -m "$path"; else echo "$path"; fi
}

bash scripts/build-web.sh
cargo build -p placewright-server -p placewright-cli -p placewright-player
rm -rf "$target/browser-check/pack"
mkdir -p "$target/browser-check"
"$target/debug/placewright-cli" pack "$target/browser-check/pack" --side client > /dev/null

PLACEWRIGHT_WEB="$(native "$target/web")"
PLACEWRIGHT_PACK="$(native "$target/browser-check/pack")"
PLACEWRIGHT_PLAYER="$(native "$target/debug/placewright-player")"
export PLACEWRIGHT_WEB PLACEWRIGHT_PACK PLACEWRIGHT_PLAYER
baseplate="${BASEPLATE:-fixtures/places/01-baseplate/Baseplate.rbxlx}"
if [[ -f "$baseplate" ]]; then
    PLACEWRIGHT_BASEPLATE="$(native "$baseplate")"
    export PLACEWRIGHT_BASEPLATE
else
    echo "browser-check: no Baseplate at $baseplate, so the game server runs a small place" >&2
fi
cargo nextest run -p placewright-server --test browser --run-ignored only --no-capture
