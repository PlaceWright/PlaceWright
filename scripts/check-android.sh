#!/usr/bin/env bash
# Checks the Android player: bash scripts/check-android.sh [--app]
#
#   (nothing)   lints it for an Android phone. scripts/check.sh does this where the tools are
#   --app       and builds the app with the quick profile, makes the packager's template of it,
#               puts a pack in that as an APK and a bundle, and has Google's tools check both,
#               as CI does on every push
#
# Needs what scripts/android-env.sh finds, and Rust's target aarch64-linux-android.
set -euo pipefail
cd "$(dirname "$0")/.."
# Whoever works at the machine goes first.
. scripts/low.sh
source scripts/android-env.sh

# With the quick build's settings, so that the lint and the build share Luau's C++ and all
# that runs here. The lint left out is wrong there: Android's Rust keeps what is a thread's
# own in another way, whose code the lint reads as ours.
cargo clippy --locked -p placewright-player --lib --target aarch64-linux-android -- -D warnings \
    -A clippy::missing_const_for_thread_local
[[ "${1:-}" == --app ]] || exit 0

python="$(command -v python3 || true)"
# On Windows `python3` can be a stub that only opens the store.
"${python:=python3}" -c '' 2>/dev/null || python=python

out=target/android/check
rm -rf "$out" && mkdir -p "$out"
bash scripts/android-build.sh --profile dev
"$python" scripts/android-template.py target/android/template.apk "$out/template.zip" \
    --aapt2 "$ANDROID_BUILD_TOOLS/aapt2"
# Any file does for a pack: nothing here reads it.
cargo run --locked -p placewright-apk --example android_outputs -- "$out/template.zip" \
    Cargo.lock dev.placewright.check crates/wizard/icon/placewright.png "$out/key" \
    "$out/check.apk" "$out/check.aab"
"$python" scripts/android-check.py --outputs "$out"
