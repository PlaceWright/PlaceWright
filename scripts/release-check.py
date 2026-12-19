"""The laid-out release, checked as a developer would use it:
python scripts/release-check.py [<release folder>]

Takes the folder scripts/release.sh lays out (by default the one for the workspace's
version under <target>/release/dist) and:

1. reads PlaceWright.exe's headers, without starting it: a window program (the GUI
   subsystem) carrying an icon and version information naming PlaceWright at the
   workspace's version; and placewright-cli.exe's: a console program;
2. runs that folder's placewright-cli: --version, check on the Baseplate, then check
   and build on a project file for the single-player game, with no --runtimes, so
   the runtimes beside it are the ones used;
3. plays the single-player game it made, hidden, with a bare environment, for a few
   frames (--hidden --frames 150 --save).

Needs the Baseplate (BASEPLATE, or fixtures/places/01-baseplate/Baseplate.rbxlx in this
checkout or the main one) and Windows. Every file it writes is under
<target>/release-check; the Baseplate is read where it is.
"""

import json
import os
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
WORK = TARGET / "release-check"
GAME = "Release Check"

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
                 folder / "runtimes" / "windows-x86_64" / "placewright-player.exe"]:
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
    project = WORK / "project" / "placewright.toml"
    project.parent.mkdir()
    project.write_text(
        f'[game]\nname = "{GAME}"\n\n'
        f'[[places]]\nid = 1\nfile = "{place.as_posix()}"\nstart = true\n'
    )
    done = run([cli, "check", project], env=env)
    if done.returncode != 0:
        fail(f"check of the project:\n{done.stdout}{done.stderr}")
    out = WORK / "out"
    done = run([cli, "build", project, "--out", out], env=env)
    if done.returncode != 0:
        fail(f"build:\n{done.stdout}{done.stderr}")
    say("build: " + "; ".join(l for l in done.stdout.splitlines() if l.startswith("made")))

    # 3. The single-player game, hidden.
    games = [out / "single-player" / f"{GAME}.exe", out / GAME / f"{GAME}.exe"]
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
