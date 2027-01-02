"""The laid-out release, checked as a developer would use it:
python scripts/release-check.py [<release folder>]

Takes the folder scripts/release.sh lays out (by default the one for the workspace's
version under <target>/release/dist) and:

1. reads PlaceWright.exe's headers, without starting it: a window program (the GUI
   subsystem) carrying an icon and version information naming PlaceWright at the
   workspace's version; and placewright-cli.exe's: a console program; and opens the
   VS Code extension, which must be of that version;
2. runs that folder's placewright-cli: --version, check on the Baseplate, then check
   and build on a project file for the single-player game, with no --runtimes, so
   the runtimes beside it are the ones used;
3. with the Android player in the release, builds the single-player game and the client
   for Android too, with no Android tool on the PATH, and checks each APK and bundle as
   far as no such tool is needed: what is in it, where the pack and the library lie, that
   the library is for a phone, stripped, and laid out for pages of 16 KB, and that every
   file of a bundle is as its signature says. scripts/android-check.py --outputs
   <target>/release-check/out/android has Google's tools check them;
4. plays the single-player game it made, hidden, with a bare environment, for a few
   frames (--hidden --frames 150 --save).

Needs the Baseplate (BASEPLATE, or fixtures/places/01-baseplate/Baseplate.rbxlx in this
checkout or the main one) and Windows. Every file it writes is under
<target>/release-check; the Baseplate is read where it is.
"""

import base64
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
WORK = TARGET / "release-check"
GAME = "Release Check"
APP_ID = "dev.placewright.releasecheck"
PAGE = 16384
ANDROID_PROJECT = f"""
[outputs]
standalone = true
standalone-android = true
client = true
client-android = true
coordinator = "https://play.example.com:50000"

[android]
standalone-app-id = "{APP_ID}"
client-app-id = "{APP_ID}.online"
"""

RT_GROUP_ICON = 14
RT_VERSION = 16
SUBSYSTEM_GUI = 2
SUBSYSTEM_CONSOLE = 3


def say(text):
    print(f"release-check: {text}", flush=True)


def fail(text):
    print(f"release-check: FAILED: {text}", file=sys.stderr, flush=True)
    sys.exit(1)


def workspace_version():
    text = (ROOT / "Cargo.toml").read_text()
    section = text.split("[workspace.package]", 1)[1]
    return re.search(r'^version = "([^"]+)"', section, re.M).group(1)


def pe(path):
    """The subsystem and the resource types at the top of the resource directory."""
    data = path.read_bytes()
    at = struct.unpack_from("<I", data, 0x3C)[0]
    if data[at:at + 4] != b"PE\0\0":
        fail(f"{path.name} is not a Windows executable")
    sections = struct.unpack_from("<H", data, at + 6)[0]
    optional_size = struct.unpack_from("<H", data, at + 20)[0]
    optional = at + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        fail(f"{path.name} is not a 64-bit executable")
    subsystem = struct.unpack_from("<H", data, optional + 68)[0]
    # The resource table is the third data directory, after 112 bytes of PE32+ fields.
    rva = struct.unpack_from("<I", data, optional + 112 + 2 * 8)[0]
    types = set()
    for i in range(sections):
        s = optional + optional_size + 40 * i
        size, address, _, raw = struct.unpack_from("<IIII", data, s + 8)
        if address <= rva < address + size:
            root = raw + rva - address
            named, ids = struct.unpack_from("<HH", data, root + 12)
            for e in range(named + ids):
                name = struct.unpack_from("<I", data, root + 16 + 8 * e)[0]
                if not name & 0x80000000:
                    types.add(name)
    return subsystem, types


def version_strings(path):
    """The version information as Windows reads it."""
    command = (f"(Get-Item -LiteralPath '{path}').VersionInfo"
               " | Select-Object ProductName, FileDescription, ProductVersion | ConvertTo-Json")
    done = run(["powershell", "-NoProfile", "-Command", command])
    if done.returncode != 0:
        fail(f"cannot read {path.name}'s version information:\n{done.stderr}")
    return json.loads(done.stdout)


def baseplate():
    given = os.environ.get("BASEPLATE")
    for path in [given, ROOT / "fixtures/places/01-baseplate/Baseplate.rbxlx",
                 ROOT.parent.parent.parent / "fixtures/places/01-baseplate/Baseplate.rbxlx"]:
        if path and Path(path).is_file():
            return Path(path).resolve()
    fail("no Baseplate: set BASEPLATE to its path")


def bare_env():
    """Only what Windows itself sets: no tool's folder on PATH."""
    windir = os.environ.get("SystemRoot", r"C:\Windows")
    keep = ["SystemRoot", "SystemDrive", "WINDIR", "TEMP", "TMP", "USERPROFILE",
            "APPDATA", "LOCALAPPDATA", "COMPUTERNAME", "USERNAME", "PROCESSOR_ARCHITECTURE",
            "NUMBER_OF_PROCESSORS", "OS", "ComSpec", "PATHEXT"]
    env = {name: os.environ[name] for name in keep if name in os.environ}
    env["PATH"] = f"{windir}\\System32;{windir};{windir}\\System32\\Wbem"
    return env


def run(args, **kw):
    return subprocess.run([str(a) for a in args], capture_output=True, text=True,
                          timeout=300, **kw)


def check_library(data, name):
    """An ELF library for 64-bit ARM, without its symbols, in segments of 16 KB pages."""
    if data[:6] != b"\x7fELF\x02\x01" or struct.unpack_from("<H", data, 18)[0] != 183:
        fail(f"the library in {name} is not for 64-bit ARM")
    segments, sections = struct.unpack_from("<QQ", data, 32)
    size, count, section_size, section_count = struct.unpack_from("<HHHH", data, 54)
    for at in range(segments, segments + size * count, size):
        if struct.unpack_from("<I", data, at)[0] == 1 and struct.unpack_from("<Q", data, at + 48)[0] % PAGE:
            fail(f"the library in {name} is not laid out for pages of 16 KB")
    for at in range(sections, sections + section_size * section_count, section_size):
        if struct.unpack_from("<I", data, at + 4)[0] == 2:
            fail(f"the library in {name} has its symbols still")


def check_apk(path, files):
    """Its files, those read where they lie being there as they are, and its signatures."""
    data = path.read_bytes()
    with zipfile.ZipFile(path) as apk:
        lacks = files - set(apk.namelist())
        if lacks:
            fail(f"{path.name} lacks {lacks}")
        for entry in apk.infolist():
            if entry.filename.endswith((".so", ".pwpack")):
                name, extra = struct.unpack_from("<HH", data, entry.header_offset + 26)
                start = entry.header_offset + 30 + name + extra
                if entry.compress_type != zipfile.ZIP_STORED or start % PAGE:
                    fail(f"{entry.filename} in {path.name} cannot be read where it lies")
            if entry.filename.endswith(".so"):
                check_library(apk.read(entry), path.name)
        directory = apk.start_dir
        if apk.testzip():
            fail(f"{path.name} is damaged")
        if APP_ID.encode("utf-16-le") not in apk.read("AndroidManifest.xml") and \
                APP_ID.encode() not in apk.read("AndroidManifest.xml"):
            fail(f"{path.name} has another app id")
    # Android's signatures are in a block before the zip's directory: pairs of a length, an
    # id and a value.
    if data[directory - 16:directory] != b"APK Sig Block 42":
        fail(f"{path.name} is not signed")
    at = directory - struct.unpack_from("<Q", data, directory - 24)[0]
    schemes = set()
    while at < directory - 24:
        size, scheme = struct.unpack_from("<QI", data, at)
        schemes.add(scheme)
        at += 8 + size
    if not {0x7109871A, 0xF05368C0} <= schemes:
        fail(f"{path.name} lacks a signature of scheme 2 or 3")


def check_aab(path, files):
    """Its files, and the digest its signature has of each."""
    with zipfile.ZipFile(path) as aab:
        names = set(aab.namelist())
        lacks = {"BundleConfig.pb", "META-INF/MANIFEST.MF"} | {f"base/{file}" for file in files}
        lacks -= names
        if lacks:
            fail(f"{path.name} lacks {lacks}")
        if not any(re.fullmatch(r"META-INF/[^/]+\.RSA", name) for name in names):
            fail(f"{path.name} is not signed")
        said = aab.read("META-INF/MANIFEST.MF").decode().replace("\r\n ", "")
        digests = dict(re.findall(r"Name: (.+)\r\nSHA-256-Digest: (\S+)", said))
        for name in names:
            if name.startswith("META-INF/"):
                continue
            data = aab.read(name)
            if digests.get(name) != base64.b64encode(hashlib.sha256(data).digest()).decode():
                fail(f"{name} in {path.name} is not what was signed")
            if name.endswith(".so"):
                check_library(data, path.name)


def check_android(folder):
    game = GAME.replace(" ", "-")
    shared = {"assets/game.pwpack", "assets/THIRD-PARTY-NOTICES.txt",
              "lib/arm64-v8a/libplacewright_player.so"}
    for side, more in [("single-player", set()), ("client", {"assets/join.toml"})]:
        apk, aab = folder / f"{game}-{side}.apk", folder / f"{game}-{side}.aab"
        for path in [apk, aab]:
            if not path.is_file():
                fail(f"the build made no {path.name}")
        check_apk(apk, shared | more | {"AndroidManifest.xml", "classes.dex", "resources.arsc"})
        check_aab(aab, shared | more | {
            "manifest/AndroidManifest.xml", "dex/classes.dex", "resources.pb"})
        say(f"{apk.name}, {apk.stat().st_size >> 20} MB, and {aab.name}, "
            f"{aab.stat().st_size >> 20} MB, are whole and signed")


def main():
    if os.name != "nt":
        fail("this check runs on Windows")
    version = workspace_version()
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else (
        TARGET / "release" / "dist" / f"PlaceWright-{version}-windows-x86_64")
    folder = folder.resolve()
    wizard = folder / "PlaceWright.exe"
    cli = folder / "placewright-cli.exe"
    for path in [wizard, cli, folder / "runtimes" / "build",
                 folder / "runtimes" / "windows-x86_64" / "placewright-player.exe",
                 folder / "runtimes" / "windows-x86_64" / "placewright-dev-player.exe",
                 folder / "placewright-vscode.vsix",
                 folder / "LICENSE-MIT", folder / "LICENSE-APACHE",
                 folder / "THIRD-PARTY-NOTICES.txt"]:
        if not path.is_file():
            fail(f"the release has no {path.relative_to(folder)}")

    # 1. The headers.
    subsystem, types = pe(wizard)
    if subsystem != SUBSYSTEM_GUI:
        fail(f"PlaceWright.exe is subsystem {subsystem}, not a window program")
    if RT_GROUP_ICON not in types or RT_VERSION not in types:
        fail(f"PlaceWright.exe lacks an icon or version information: resource types {types}")
    strings = version_strings(wizard)
    expected = {"ProductName": "PlaceWright", "FileDescription": "PlaceWright",
                "ProductVersion": version}
    if strings != expected:
        fail(f"PlaceWright.exe's version information is {strings}, not {expected}")
    say(f"PlaceWright.exe is a window program with an icon and version {version}")
    subsystem, _ = pe(cli)
    if subsystem != SUBSYSTEM_CONSOLE:
        fail(f"placewright-cli.exe is subsystem {subsystem}, not a console program")
    say("placewright-cli.exe is a console program")
    with zipfile.ZipFile(folder / "placewright-vscode.vsix") as vsix:
        if vsix.testzip():
            fail("the VS Code extension is damaged")
        theirs = json.loads(vsix.read("extension/package.json"))["version"]
        if theirs != version:
            fail(f"the VS Code extension is of version {theirs}, not {version}")
    say("the VS Code extension is whole and of the same version")

    # 2. The command, from the release folder.
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    env = bare_env()
    done = run([cli, "--version"], env=env)
    if done.returncode != 0 or not done.stdout.startswith("placewright "):
        fail(f"--version:\n{done.stdout}{done.stderr}")
    say(f"--version: {done.stdout.strip()}")
    place = baseplate()
    done = run([cli, "check", place], env=env)
    if done.returncode != 0 or "unresolved: none" not in done.stdout:
        fail(f"check of the Baseplate:\n{done.stdout}{done.stderr}")
    say("check reads the Baseplate with nothing unresolved")
    android = (folder / "runtimes" / "android" / "placewright-player.zip").is_file()
    if not android:
        say("the release has no Android player, so nothing is checked of one")
    project = WORK / "project" / "placewright.toml"
    project.parent.mkdir()
    project.write_text(
        f'[game]\nname = "{GAME}"\n\n'
        f'[[places]]\nid = 1\nfile = "{place.as_posix()}"\nstart = true\n'
        + (ANDROID_PROJECT if android else "")
    )
    done = run([cli, "check", project], env=env)
    if done.returncode != 0:
        fail(f"check of the project:\n{done.stdout}{done.stderr}")
    out = WORK / "out"
    done = run([cli, "build", project, "--out", out], env=env)
    if done.returncode != 0:
        fail(f"build:\n{done.stdout}{done.stderr}")
    say("build: " + "; ".join(l for l in done.stdout.splitlines() if l.startswith("made")))

    if not (out / "single-player" / "windows" / "THIRD-PARTY-NOTICES.txt").is_file():
        fail("the single-player game has no THIRD-PARTY-NOTICES.txt")

    # 3. The Android outputs.
    if android:
        check_android(out / "android")

    # 4. The single-player game, hidden.
    games = [out / "single-player" / "windows" / f"{GAME.replace(' ', '-')}.exe"]
    game = next((g for g in games if g.is_file()), None)
    if game is None:
        fail(f"no single-player game in {out}: {sorted(p.name for p in out.iterdir())}")
    done = run([game, "--hidden", "--frames", "150", "--save", WORK / "save"], env=env)
    if done.returncode != 0:
        fail(f"the single-player game did not play:\n{done.stdout}{done.stderr}")
    say(f"{game.relative_to(out)} played 150 frames hidden")
    say("the release works")


if __name__ == "__main__":
    main()
