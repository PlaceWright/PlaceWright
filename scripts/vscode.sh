#!/usr/bin/env bash
# Builds our VS Code extension, in vscode/, and packs it in the file that VS Code installs:
#   bash scripts/vscode.sh [<file.vsix>]   default: target/vscode/placewright-<version>.vsix
#   bash scripts/vscode.sh --test          compiles it, runs its tests and packs it
#
# Needs Node 22.2 or later, with npm. The compiler and the types of Node and VS Code are
# fetched from npm the first time and when their versions change, at the versions and the
# sums in vscode/package-lock.json. What is packed holds none of them, and fetches nothing.
#
# It installs the extension nowhere and publishes it nowhere.
set -euo pipefail
cd "$(dirname "$0")/.."

test=0
if [[ "${1:-}" == --test ]]; then
    test=1
    shift
fi
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
out="${1:-${CARGO_TARGET_DIR:-target}/vscode/placewright-$version.vsix}"

if ! cmp -s vscode/package-lock.json vscode/node_modules/.fetched; then
    # No package's own scripts are run.
    (cd vscode && npm ci --ignore-scripts --no-audit --no-fund --loglevel=error) >&2
    cp vscode/package-lock.json vscode/node_modules/.fetched
fi
rm -rf vscode/out
node vscode/node_modules/typescript/bin/tsc -p vscode
if [[ "$test" == 1 ]]; then
    node --test vscode/out/test/*.test.js
fi
node vscode/pack.mjs "$version" "$out"
