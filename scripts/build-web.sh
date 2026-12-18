#!/usr/bin/env bash
# Builds the browser client: bash scripts/build-web.sh [--dev]
#
# Writes the page, the WASI functions and the module to <target>/web, where <target> is
# CARGO_TARGET_DIR or target. Serve that folder over HTTP (localhost counts as secure)
# and open it in a browser with WebGPU.
#
# Needs the WASI SDK (see scripts/wasm-env.sh) and the `wasm-bindgen` tool of the
# version Cargo.lock holds. One is looked for on the PATH, then in <target>/tools/bin,
# then in wasm-pack's cache; with none, it is installed into <target>/tools.
set -euo pipefail
cd "$(dirname "$0")/.."

profile=web
[[ "${1:-}" == "--dev" ]] && profile=dev
target="${CARGO_TARGET_DIR:-target}"
out="$target/web"

source scripts/wasm-env.sh

version="$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"$/\1/p')"
bindgen=""
for candidate in "$(command -v wasm-bindgen || true)" "$target/tools/bin/wasm-bindgen" \
    "${LOCALAPPDATA:-$HOME/.cache}"/.wasm-pack/wasm-bindgen-*/wasm-bindgen \
    "$HOME"/.cache/.wasm-pack/wasm-bindgen-*/wasm-bindgen; do
    [[ -n "$candidate" ]] || continue
    [[ -x "$candidate" || -x "$candidate.exe" ]] || continue
    if [[ "$("$candidate" --version 2>/dev/null)" == "wasm-bindgen $version" ]]; then
        bindgen="$candidate"
        break
    fi
done
if [[ -z "$bindgen" ]]; then
    echo "build-web: installing wasm-bindgen $version into $target/tools" >&2
    cargo install wasm-bindgen-cli --version "$version" --locked --root "$target/tools"
    bindgen="$target/tools/bin/wasm-bindgen"
fi

LUAU_CXXFLAGS="$WASM_LUAU_CXXFLAGS" cargo build -p placewright-browser \
    --target wasm32-unknown-unknown --profile "$profile"
[[ "$profile" == dev ]] && built=debug || built="$profile"

rm -rf "$out"
mkdir -p "$out"
"$bindgen" --target web --no-typescript --out-dir "$out/pkg" \
    "$target/wasm32-unknown-unknown/$built/placewright_browser.wasm"
cp crates/browser/page/* "$out/"
echo "build-web: $out ($(wc -c < "$out/pkg/placewright_browser_bg.wasm") bytes of module)" >&2
