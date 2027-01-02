#!/usr/bin/env bash
# Lays out PlaceWright's release for Windows, zips it and, with Inno Setup, makes its
# installer:
#   bash scripts/release.sh [--no-web | --web-from <folder>] [--linux]
#       [--linux-server <file>] [--linux-player <file>]
#       [--android | --android-player <file> [--android-symbols <file>]]
#   bash scripts/release.sh --folder-only [the same]
#   bash scripts/release.sh --package-only [--web-from <folder>]
#       [--linux-server <file>] [--linux-player <file>]
#       [--android-player <file> [--android-symbols <file>]]
#
# Writes, under <target>/release/dist (<target> is CARGO_TARGET_DIR or target):
#   PlaceWright-<version>-windows-x86_64/        the release folder:
#       PlaceWright.exe                          the wizard, a window program
#       placewright-cli.exe                      the command
#       placewright-vscode.vsix                  the VS Code extension
#       runtimes/                                what fill-runtimes.sh made, with build
#       README.txt, LICENSE-MIT, LICENSE-APACHE, THIRD-PARTY-NOTICES.txt
#   PlaceWright-<version>-windows-x86_64.zip     that folder, zipped
#   PlaceWright-<version>-setup.exe              the installer, when ISCC is found
#   PlaceWright-<version>-android-symbols.zip    what a crash of the Android player is read
#                                                with, when it is built or given
#
# <version> is the workspace's version in Cargo.toml. The runtimes are those of
# fill-runtimes.sh --dist, with --web unless --no-web; --web-from takes the browser client
# build-web.sh made elsewhere (as CI does on Linux) in its place. --linux builds the Linux server and
# player in a container as fill-runtimes.sh does; --linux-server and --linux-player put ones built
# elsewhere (as CI does on Linux, from the same commit) in runtimes/linux-x86_64. Without
# either a release lacks that program, and the packager says so when it skips it.
#
# --android builds the Android player's template as fill-runtimes.sh does; --android-player
# puts one made elsewhere by android-build.sh and android-template.py, from the same commit,
# in runtimes/android, and --android-symbols its symbols beside the release. The template is
# not signed: each game's own key signs what is made of it.
#
# --folder-only stops at the folder. --package-only takes the folder as it is, adds the
# files it is given that were built elsewhere, and makes the zip and the installer.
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
android=0
android_player=""
android_symbols=""
folder_only=0
package_only=0
while [[ $# -gt 0 ]]; do
    case "$1" in
        --no-web) web=0 ;;
        --web-from) shift; web=0; web_from="${1:?--web-from needs a folder}" ;;
        --linux) linux=1 ;;
        --android) android=1 ;;
        --android-player) shift; android_player="${1:?--android-player needs a file}" ;;
        --android-symbols) shift; android_symbols="${1:?--android-symbols needs a file}" ;;
        --folder-only) folder_only=1 ;;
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

# With --package-only the folder is there already, signed perhaps.
if [[ "$package_only" == 1 ]]; then
    [[ -d "$folder" ]] || { echo "release: no $folder to package" >&2; exit 1; }
    rm -f "$dist/$name.zip"
else
# The runtimes, then the two programs, with the C runtime linked in, so that none needs
# the Visual C++ runtime installed.
fill=(--dist)
[[ "$web" == 1 ]] && fill+=(--web)
[[ "$linux" == 1 ]] && fill+=(--linux)
[[ "$android" == 1 ]] && fill+=(--android)
bash scripts/fill-runtimes.sh "${fill[@]}"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"
cargo build --release -p placewright-wizard -p placewright-cli
cargo build --release -p placewright-wizard --example stamp

symbols="$dist/PlaceWright-$version-android-symbols.zip"
rm -rf "$folder" "$dist/$name.zip" "$symbols"
mkdir -p "$folder"
cp "$target/release/PlaceWright.exe" "$target/release/placewright-cli.exe" "$folder/"
cp -r "$target/release/runtimes" "$folder/runtimes"
bash scripts/vscode.sh "$folder/placewright-vscode.vsix"
[[ "$android" == 1 ]] && cp target/android/symbols.zip "$symbols"

# The mark and the version on both programs, and the mark as the installer's icon.
"$target/release/examples/stamp.exe" "$version" \
    "$folder/PlaceWright.exe" "$folder/placewright-cli.exe" --ico "$dist/placewright.ico"

cp LICENSE-MIT LICENSE-APACHE "$folder/runtimes/THIRD-PARTY-NOTICES.txt" "$folder/"

cat > "$folder/README.txt" <<EOF
PlaceWright $version

A Roblox-compatible game engine. It turns a game's place files into a standalone
game you own and host.

  PlaceWright.exe       opens the wizard: choose place files and outputs, then Build.
  placewright-cli.exe   the same from a terminal:
                          placewright-cli check placewright.toml
                          placewright-cli build placewright.toml
                          placewright-cli help
  placewright-vscode.vsix
                        the extension for VS Code: in its Extensions view,
                        choose Install from VSIX.
  runtimes\\             the prebuilt game programs the builds are made from. Keep it
                        beside the two programs.

Documentation: https://github.com/PlaceWright/PlaceWright

Not affiliated with Roblox Corporation.
EOF
# Windows line ends, for Notepad of old.
sed -i 's/$/\r/' "$folder/README.txt"
fi

# What was built elsewhere.
if [[ -n "$linux_server" ]]; then
    mkdir -p "$folder/runtimes/linux-x86_64"
    cp "$linux_server" "$folder/runtimes/linux-x86_64/placewright-server"
fi
if [[ -n "$linux_player" ]]; then
    mkdir -p "$folder/runtimes/linux-x86_64"
    cp "$linux_player" "$folder/runtimes/linux-x86_64/placewright-player"
fi
if [[ -n "$android_player" ]]; then
    mkdir -p "$folder/runtimes/android"
    cp "$android_player" "$folder/runtimes/android/placewright-player.zip"
fi
if [[ -n "$android_symbols" ]]; then
    cp "$android_symbols" "$dist/PlaceWright-$version-android-symbols.zip"
fi
if [[ -n "$web_from" ]]; then
    rm -rf "$folder/runtimes/web"
    cp -r "$web_from" "$folder/runtimes/web"
fi

if [[ "$folder_only" == 1 ]]; then
    echo "release: $folder" >&2
    exit 0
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
