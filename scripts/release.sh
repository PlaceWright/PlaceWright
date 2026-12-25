#!/usr/bin/env bash
# Lays out PlaceWright's release for Windows, zips it and, with Inno Setup, makes its
# installer:
#   bash scripts/release.sh [--no-web | --web-from <folder>] [--linux]
#       [--linux-server <file>] [--linux-player <file>]
#   bash scripts/release.sh --package-only
#
# Writes, under <target>/release/dist (<target> is CARGO_TARGET_DIR or target):
#   PlaceWright-<version>-windows-x86_64/        the release folder:
#       PlaceWright.exe                          the wizard, a window program
#       placewright-cli.exe                      the command
#       runtimes/                                what fill-runtimes.sh made, with build
#       README.txt
#   PlaceWright-<version>-windows-x86_64.zip     that folder, zipped
#   PlaceWright-<version>-setup.exe              the installer, when ISCC is found
#
# <version> is the workspace's version in Cargo.toml. The runtimes are those of
# fill-runtimes.sh, with --web unless --no-web; --web-from takes the browser client
# build-web.sh made elsewhere (as CI does on Linux) in its place. --linux builds the Linux server and
# player in WSL as fill-runtimes.sh does; --linux-server and --linux-player put ones built
# elsewhere (as CI does on Linux, from the same commit) in runtimes/linux-x86_64. Without
# either a release lacks that program, and the packager says so when it skips it.
#
# Inno Setup's compiler is looked for as ISCC (or ISCC_PATH), then where its installer
# puts it. Without it the installer is skipped and said so; the zip is still made.
#
# Signing happens outside this script, in the release workflow: the folder's programs
# are signed after it is laid out, --package-only then makes the zip and the installer
# again from the signed folder, and the installer is signed last; see
# .claude/docs/release.md.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

web=1
web_from=""
linux=0
linux_server=""
linux_player=""
package_only=0
while [[ $# -gt 0 ]]; do
    case "$1" in
        --no-web) web=0 ;;
        --web-from) shift; web=0; web_from="${1:?--web-from needs a folder}" ;;
        --linux) linux=1 ;;
        --package-only) package_only=1 ;;
        --linux-server) shift; linux_server="${1:?--linux-server needs a file}" ;;
        --linux-player) shift; linux_player="${1:?--linux-player needs a file}" ;;
        *) echo "release: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *) echo "release: the release is laid out on Windows" >&2; exit 1 ;;
esac

version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
[[ -n "$version" ]] || { echo "release: no workspace version in Cargo.toml" >&2; exit 1; }
name="PlaceWright-$version-windows-x86_64"
dist="$target/release/dist"
folder="$dist/$name"

# With --package-only the folder is taken as it is, signed perhaps, and only the zip
# and the installer are made again.
if [[ "$package_only" == 1 ]]; then
    [[ -d "$folder" ]] || { echo "release: no $folder to package" >&2; exit 1; }
    rm -f "$dist/$name.zip"
else
# The runtimes, then the two programs with the same flags, so nothing builds twice and
# none needs the Visual C++ runtime installed.
fill=()
[[ "$web" == 1 ]] && fill+=(--web)
[[ "$linux" == 1 ]] && fill+=(--linux)
bash scripts/fill-runtimes.sh "${fill[@]}"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"
cargo build --release -p placewright-wizard -p placewright-cli
cargo build --release -p placewright-wizard --example stamp

rm -rf "$folder" "$dist/$name.zip"
mkdir -p "$folder"
cp "$target/release/PlaceWright.exe" "$target/release/placewright-cli.exe" "$folder/"
cp -r "$target/release/runtimes" "$folder/runtimes"
if [[ -n "$linux_server" ]]; then
    mkdir -p "$folder/runtimes/linux-x86_64"
    cp "$linux_server" "$folder/runtimes/linux-x86_64/placewright-server"
fi
if [[ -n "$linux_player" ]]; then
    mkdir -p "$folder/runtimes/linux-x86_64"
    cp "$linux_player" "$folder/runtimes/linux-x86_64/placewright-player"
fi
if [[ -n "$web_from" ]]; then
    rm -rf "$folder/runtimes/web"
    cp -r "$web_from" "$folder/runtimes/web"
fi

# The mark and the version on both programs, and the mark as the installer's icon.
"$target/release/examples/stamp.exe" "$version" \
    "$folder/PlaceWright.exe" "$folder/placewright-cli.exe" --ico "$dist/placewright.ico"

for licence in LICENSE LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.txt; do
    [[ -f "$licence" ]] && cp "$licence" "$folder/"
done

cat > "$folder/README.txt" <<EOF
PlaceWright $version

A Roblox-compatible game engine. It turns a game's place files into a standalone
game you own and host.

  PlaceWright.exe       opens the wizard: choose place files and outputs, then Build.
  placewright-cli.exe   the same from a terminal:
                          placewright-cli check placewright.toml
                          placewright-cli build placewright.toml
                          placewright-cli help
  runtimes\\             the prebuilt game programs the builds are made from. Keep it
                        beside the two programs.

Documentation: https://github.com/PlaceWright/PlaceWright

Not affiliated with Roblox Corporation.
EOF
# Windows line ends, for Notepad of old.
sed -i 's/$/\r/' "$folder/README.txt"
fi

# The zip holds the folder under its name.
(cd "$dist" && python -c "import sys, zipfile, pathlib
root = pathlib.Path(sys.argv[1])
with zipfile.ZipFile(sys.argv[1] + '.zip', 'w', zipfile.ZIP_DEFLATED) as z:
    for path in sorted(root.rglob('*')):
        z.write(path, path.as_posix())" "$name")
echo "release: $dist/$name.zip" >&2

iscc="${ISCC_PATH:-$(command -v ISCC || command -v iscc || true)}"
for candidate in "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" "/c/Program Files/Inno Setup 6/ISCC.exe" \
    "${LOCALAPPDATA:-}/Programs/Inno Setup 6/ISCC.exe"; do
    [[ -z "$iscc" && -f "$candidate" ]] && iscc="$candidate"
done
if [[ -n "$iscc" ]]; then
    # Whole paths: the compiler reads a relative one from the script's folder.
    win() { cygpath -wa "$1"; }
    # Git Bash would turn the compiler's /switches into paths.
    MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' "$iscc" /Q "/DAppVersion=$version" "/DSourceDir=$(win "$folder")" \
        "/DIconFile=$(win "$dist/placewright.ico")" "/DOutputDir=$(win "$dist")" \
        "/DOutputName=PlaceWright-$version-setup" "$(win "$PWD/installer/placewright.iss")"
    echo "release: $dist/PlaceWright-$version-setup.exe" >&2
else
    echo "release: Inno Setup's ISCC not found, so no installer; the zip is made" >&2
fi
