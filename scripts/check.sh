#!/usr/bin/env bash
# The checks. Run it before pushing: bash scripts/check.sh
#   --quick   without the browser lint, for the loop while working
#   --ci      with the builds and doc tests that CI adds
#   --warm    builds what the check builds and checks nothing, so that the next is quick
# Needs cargo-nextest: cargo install cargo-nextest --locked
set -euo pipefail
cd "$(dirname "$0")/.."
# Whoever works at the machine goes first.
. scripts/low.sh

MODE="${1:-}"
case "$MODE" in
"" | --quick | --ci | --warm) ;;
*)
    echo "check: unknown option $MODE: --quick, --ci or --warm" >&2
    exit 2
    ;;
esac

# Crates that must build for the browser.
CLIENT_SAFE=(-p placewright-core -p placewright-classdata -p placewright-script -p placewright-render -p placewright-scene -p placewright-physics -p placewright-path -p placewright-character -p placewright-rig -p placewright-players -p placewright-starter -p placewright-transport -p placewright-replication -p placewright-roles -p placewright-sound -p placewright-video -p placewright-text -p placewright-gui -p placewright-interact -p placewright-chat -p placewright-terrain -p placewright-mesh -p placewright-solid -p placewright-login -p placewright-simulation -p placewright-client -p placewright-view -p placewright-browser -p placewright-pack)

# The script crate compiles Luau's C++, which needs the WASI SDK for the browser.
# REQUIRE_WASI_SDK=1 (set in CI) makes a missing SDK an error instead of a skip.
if source scripts/wasm-env.sh; then
    WASM_CRATES=("${CLIENT_SAFE[@]}")
elif [[ "${REQUIRE_WASI_SDK:-0}" == 1 ]]; then
    exit 1
else
    echo "check: WASI SDK missing, skipping the browser build of placewright-script" >&2
    WASM_CRATES=(-p placewright-core -p placewright-classdata -p placewright-render -p placewright-scene -p placewright-physics -p placewright-path -p placewright-character -p placewright-rig -p placewright-players -p placewright-starter -p placewright-transport -p placewright-replication -p placewright-roles -p placewright-sound -p placewright-video -p placewright-text -p placewright-gui -p placewright-interact -p placewright-chat -p placewright-terrain -p placewright-mesh -p placewright-solid -p placewright-login -p placewright-pack)
fi

# Luau's wasm compiler flags must not reach the native build.
wasm() { LUAU_CXXFLAGS="${WASM_LUAU_CXXFLAGS:-}" "$@"; }

if [[ "$MODE" == --warm ]]; then
    # With the check's own arguments: with others it lints every crate again.
    cargo clippy --workspace --all-targets -- -D warnings
    wasm cargo clippy "${WASM_CRATES[@]}" --target wasm32-unknown-unknown -- -D warnings
    # Starts each test program once to list its tests, which has a virus scanner read it.
    cargo nextest run --workspace --no-run
    exit 0
fi

# Every relative link in the Markdown docs leads to a file and a heading. Needs
# Python 3, and is skipped without it.
# The first name that runs: on Windows `python3` can be a stub that only opens the store.
PYTHON=""
for candidate in python3 python py; do
    if "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 6))' 2>/dev/null; then
        PYTHON=$candidate
        break
    fi
done
if [[ -n "$PYTHON" ]]; then
    "$PYTHON" scripts/check-links.py
    "$PYTHON" scripts/check-features.py
else
    echo "check: Python 3 missing, skipping the checks of links and features" >&2
fi

# The relay of single-player purchases is JavaScript, as its hosts run it. Needs Node 20 or
# later; REQUIRE_NODE=1 (set in CI) makes a missing one an error instead of a skip. So is
# the VS Code extension, which needs npm too.
if command -v node >/dev/null; then
    node --test crates/payments/relay/tests/*.test.mjs
    bash scripts/vscode.sh --test
elif [[ "${REQUIRE_NODE:-0}" == 1 ]]; then
    echo "check: Node missing, which the tests of the relay and the VS Code extension need" >&2
    exit 1
else
    echo "check: Node missing, skipping the tests of the relay and the VS Code extension" >&2
fi

# --quick is the loop while working on native code: format, lint and tests, with no
# browser lint. The whole check still runs before a slice is called done.
if [[ "$MODE" == --quick ]]; then
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo nextest run --workspace
    exit 0
fi

# The server executable links no renderer and no window.
if cargo tree -p placewright-server -e normal,build --prefix none | grep -E '^(wgpu|winit|placewright-render|placewright-scene) '; then
    echo "check: placewright-server links a renderer or a window" >&2
    exit 1
fi

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
wasm cargo clippy "${WASM_CRATES[@]}" --target wasm32-unknown-unknown -- -D warnings

# The Android player, where its tools are. Not with --ci: a job of its own there lints it and
# builds its app, with scripts/check-android.sh --app.
if [[ "$MODE" == --ci ]]; then
    echo "check: the Android player is for scripts/check-android.sh --app"
elif (source scripts/android-env.sh) 2>/dev/null &&
    [[ -d "$(rustc --print target-libdir --target aarch64-linux-android)" ]]; then
    bash scripts/check-android.sh
else
    echo "check: no Android tools, skipping the Android player's lint: see scripts/android-tools.sh" >&2
fi

# --ci adds what seldom finds more than the lints and the tests do, and takes minutes:
# the programs with no test's features turned on, the browser's code generated and
# linked, and the doc tests, which nextest does not run.
if [[ "$MODE" == --ci ]]; then
    cargo build --workspace
    wasm cargo build "${WASM_CRATES[@]}" --target wasm32-unknown-unknown
    cargo test --workspace --doc
fi

# Builds the programs that tests start, too. .config/nextest.toml has the order. With --ci
# a failure stops no other test, as a run there is long and is to say all that is wrong.
ALL=()
if [[ "$MODE" == --ci ]]; then ALL=(--no-fail-fast); fi
cargo nextest run --workspace ${ALL[@]+"${ALL[@]}"}
