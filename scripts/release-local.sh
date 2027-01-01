#!/usr/bin/env bash
# Makes PlaceWright's release on this machine, as .github/workflows/release.yml does on
# GitHub's, in a fraction of the time. On Windows in Git Bash:
#   bash scripts/release-local.sh [--publish] [<commit>]
#
# Builds <commit> (HEAD unless said), never the files being worked on, in a worktree of
# its own, .claude/worktrees/release, whose build folder stays for the next release. Five
# parts build at the same time, each with a quarter of the processors:
#   windows   release.sh --folder-only, the programs played and built twice by dist.sh
#   programs  the wizard and the command, which release.sh then finds built
#   linux     linux-build.sh trained, the same in a container, then tried on each system
#   web       build-web.sh
#   android   the Android player's template and its symbols
# release.sh --package-only then puts them together, and release-check.py builds and plays
# a game with what came out. The files are left in that worktree's target/release/dist,
# and what each part said in target/release-local/<part>.log.
#
# --publish then tags the commit v<version>, pushes the tag and uploads the files to a
# draft prerelease, for the owner to look over and publish. It stops before it builds
# unless the commit is on GitHub's main, CI passed for it, and the tag is new. Without it
# nothing leaves this machine.
#
# Needs Docker, Python 3, Inno Setup 6, the WASI SDK, what android-tools.sh downloads, and
# `rustup component add llvm-tools`; and gh to publish. The files are not signed: signing
# is done by the workflow alone. See .claude/docs/release.md.
set -euo pipefail
cd "$(dirname "$0")/.."

publish=0
commit=HEAD
while [[ $# -gt 0 ]]; do
    case "$1" in
        --publish) publish=1 ;;
        -*) echo "release-local: unknown option $1" >&2; exit 2 ;;
        *) commit="$1" ;;
    esac
    shift
done
commit="$(git rev-parse --verify "$commit^{commit}")"
say() { echo "release-local: $*" >&2; }
stop() { say "$*"; exit 1; }

# What is missing is said now, and not after the long builds.
docker info >/dev/null 2>&1 || stop "Docker is not running"
[[ -n "${ISCC_PATH:-$(command -v ISCC || true)}" || -f "${LOCALAPPDATA:-}/Programs/Inno Setup 6/ISCC.exe" ||
    -f "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" || -f "/c/Program Files/Inno Setup 6/ISCC.exe" ]] ||
    stop "Inno Setup 6 is missing: winget install JRSoftware.InnoSetup"
(source scripts/wasm-env.sh && source scripts/android-env.sh) || stop "a tool is missing, as said above"

# The worktree, at the commit. Another release under way would have its files changed.
tree="$(git rev-parse --path-format=absolute --git-common-dir)"
tree="${tree%/.git}/.claude/worktrees/release"
[[ -e "$tree/.git" ]] || git worktree add --detach "$tree" "$commit"
mkdir "$tree/.releasing" 2>/dev/null ||
    stop "a release is under way in $tree; if none is, remove its folder .releasing"
trap 'rmdir "$tree/.releasing"' EXIT
git -C "$tree" checkout --quiet --force --detach "$commit"
cd "$tree"
unset CARGO_TARGET_DIR

python scripts/release-notes.py >/dev/null
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
tag="v$version"
if [[ "$publish" == 1 ]]; then
    git fetch --quiet origin main
    git merge-base --is-ancestor "$commit" FETCH_HEAD || stop "$commit is not on GitHub's main: push it first"
    [[ -z "$(git ls-remote origin "refs/tags/$tag")" ]] || stop "GitHub has the tag $tag already"
    ! git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null || stop "there is a tag $tag here already"
    passed="$(gh run list --workflow ci.yml --commit "$commit" --json conclusion --jq '.[0].conclusion')"
    [[ "$passed" == success ]] || stop "CI has not passed for $commit (${passed:-no finished run})"
fi
say "$tag from $(git log -1 --format='%h %s')"

logs="$tree/target/release-local"
given="$logs/given"
rm -rf "$logs"
mkdir -p "$given"
# No shared compile cache: what ships is compiled from the source here.
export RUSTC_WRAPPER=""
export CARGO_BUILD_JOBS=$(($(nproc) / 4 > 0 ? $(nproc) / 4 : 1))

windows() {
    DIST_ARGS="--need-profile --locked" bash scripts/release.sh --folder-only --no-web
}
programs() {
    # With the flags release.sh gives them, or it would build them again.
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"
    cargo build --release -p placewright-cli
    cargo build --release -p placewright-wizard -p placewright-cli
    cargo build --release -p placewright-wizard --example stamp
}
linux() {
    VOLUME=placewright-release bash scripts/linux-build.sh trained "$given/linux"
    python scripts/linux-needs.py "$given"/linux/placewright-*
    bash scripts/linux-try.sh "$given/linux"
}
web() {
    bash scripts/build-web.sh
}
android() {
    bash scripts/android-build.sh --profile dist
    source scripts/android-env.sh
    python scripts/android-template.py target/android/template.apk \
        "$given/android-player.zip" --aapt2 "$ANDROID_BUILD_TOOLS/aapt2"
}

SECONDS=0
minutes() { printf '%d:%02d' $(($1 / 60)) $(($1 % 60)); }
parts=(windows programs linux web android)
running=()
for part in "${parts[@]}"; do
    # A shell of its own, so that it stops at its first failure.
    (
        code=0
        export given
        bash -c "set -euo pipefail; $(declare -f "$part"); $part" >"$logs/$part.log" 2>&1 || code=$?
        say "$part $([[ "$code" == 0 ]] && echo done || echo FAILED) after $(minutes "$SECONDS")"
        exit "$code"
    ) &
    running+=("$!")
done
failed=()
for i in "${!parts[@]}"; do
    wait "${running[$i]}" || failed+=("${parts[$i]}")
done
for part in "${failed[@]}"; do
    say "the end of $logs/$part.log:"
    tail -n 30 "$logs/$part.log" >&2
done
[[ ${#failed[@]} == 0 ]] || exit 1

bash scripts/release.sh --package-only --web-from target/web \
    --linux-server "$given/linux/placewright-server" \
    --linux-player "$given/linux/placewright-player" \
    --android-player "$given/android-player.zip" \
    --android-symbols target/android/symbols.zip
say "packaged after $(minutes "$SECONDS")"
python scripts/release-check.py
say "checked after $(minutes "$SECONDS")"

dist="$tree/target/release/dist"
files=("$dist/PlaceWright-$version-windows-x86_64.zip" "$dist/PlaceWright-$version-setup.exe")
ls -l "${files[@]}"

if [[ "$publish" == 1 ]]; then
    python scripts/release-notes.py "$tag" >"$logs/notes.md"
    git tag "$tag" "$commit"
    git push origin "refs/tags/$tag"
    gh release create "$tag" --verify-tag --draft --prerelease \
        --title "PlaceWright $version" --notes-file "$logs/notes.md" "${files[@]}"
    say "the draft is up after $(minutes "$SECONDS"): look it over and publish it"
fi
