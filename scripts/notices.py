#!/usr/bin/env python3
"""Writes the licences of everything PlaceWright's programs are made with:
python3 scripts/notices.py <file>

A release carries the file beside its programs, and the packager puts it in every
game it makes, since a game holds our player or server and so all that is in them.

It holds PlaceWright's own licence, then each crate that Cargo.lock has for the shipped
programs, on Windows, on Linux, on Android and in the browser, then what is no crate: Rust's own
library, the C and C++ libraries linked in, and the fonts. Crates for building are
counted too, as some carry C++ that is linked in, such as Luau's; naming one too many does
no harm. Each licence's text is written once, with all it is the licence of.

A crate's licence files are read from its source, which cargo downloads if it is not
there. For a crate that ships none, WITHOUT_A_FILE names a file in installer/licences,
taken from the project's own repository. A crate with neither fails the run, so a new
dependency cannot be shipped without its notice.
"""

import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEXTS = ROOT / "installer" / "licences"
FONTS = ROOT / "assets" / "fonts"

# The programs of a release, by the target they are built for.
NATIVE = [
    "placewright-player", "placewright-server", "placewright-cli", "placewright-wizard",
    "placewright-inspect",
]
SHIPPED = {
    "x86_64-pc-windows-msvc": NATIVE,
    "x86_64-unknown-linux-gnu": NATIVE,
    "aarch64-linux-android": ["placewright-player"],
    "wasm32-unknown-unknown": ["placewright-browser"],
}

# Crates whose package holds no licence file, by the start of their names: the file in
# installer/licences with what their project's repository says.
WITHOUT_A_FILE = {
    "accesskit": "accesskit",
    "aotuv_lancer_vorbis_sys": "vorbis-rs",
    "asn1-rs-impl": "asn1-rs",
    "bcdec_rs": "image_dds",
    "clipboard-win": "clipboard-win",
    "dasp_sample": "dasp",
    "ecolor": "egui",
    "eframe": "egui",
    "egui": "egui",
    "emath": "egui",
    "epaint": "egui",
    "gilrs": "gilrs",
    "gl_generator": "apache-2.0",
    "httlib-huffman": "httlib-rs",
    "ispc_rt": "ispc-rs",
    "jni": "jni",
    "jni-sys": "jni-sys",
    "khronos_api": "apache-2.0",
    "mlua-sys": "mlua",
    "ndk": "ndk",
    "ogg_next_sys": "vorbis-rs",
    "parry3d": "rapier",
    "profiling": "profiling",
    "rapier3d": "rapier",
    "rbx_": "rbx-dom",
    "rstar": "rstar",
    "spirv": "apache-2.0",
    "vorbis_rs": "vorbis-rs",
    "wtransport": "wtransport",
    "xml-rs": "xml-rs",
}

# What is linked in and is no crate, or is inside one that does not say so: its name,
# licence, address and file in installer/licences.
OTHERS = [
    ("The Rust standard library", "MIT OR Apache-2.0", "https://github.com/rust-lang/rust",
     "rust-library"),
    ("Intel ISPC Texture Compressor, in intel_tex_2", "MIT",
     "https://github.com/GameTechDev/ISPCTextureCompressor", "ispc-texture-compressor"),
    ("Arm's ASTC Encoder, in ctt-astcenc", "Apache-2.0",
     "https://github.com/ARM-software/astc-encoder", "apache-2.0"),
    ("wasi-libc, in the browser client", "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
     "https://github.com/WebAssembly/wasi-libc", "wasi-libc"),
    ("musl, in wasi-libc", "MIT", "https://musl.libc.org", "musl"),
    ("LLVM's libc++, libc++abi and compiler-rt, in the browser client and the Android app",
     "Apache-2.0 WITH LLVM-exception", "https://github.com/llvm/llvm-project", "llvm"),
    ("AndroidX Core, in the Android app", "Apache-2.0",
     "https://developer.android.com/jetpack/androidx/releases/core", "apache-2.0"),
    ("GameActivity and GameTextInput of the Android Game Development Kit, in the Android app",
     "Apache-2.0", "https://developer.android.com/games/agdk", "apache-2.0"),
    # With the texts of what is inside it, as its AAR has them.
    ("Google Play Billing Library, in the Android app",
     "Android Software Development Kit License Agreement, which is no open-source licence",
     "https://developer.android.com/google/play/billing", "google-play-billing"),
    ("AndroidX Activity, Annotation, Arch Core, Collection, Credentials, Lifecycle, SavedState, Tracing and "
     "VersionedParcelable, in the Android app", "Apache-2.0",
     "https://github.com/androidx/androidx", "apache-2.0"),
    ("Google's Datatransport and Firebase Encoders, in the Android app", "Apache-2.0",
     "https://github.com/firebase/firebase-android-sdk", "apache-2.0"),
    ("Kotlin's standard library, in the Android app", "Apache-2.0",
     "https://github.com/JetBrains/kotlin", "apache-2.0"),
    ("Guava's ListenableFuture, in the Android app", "Apache-2.0",
     "https://github.com/google/guava", "apache-2.0"),
    ("javax.inject, in the Android app", "Apache-2.0",
     "https://github.com/javax-inject/javax-inject", "apache-2.0"),
    ("Google's libraries for signing in, in the Android app",
     "Android Software Development Kit License", "https://developer.android.com/studio/terms.html",
     "play-services"),
    ("List of Dirty, Naughty, Obscene, and Otherwise Bad Words, changed, in the text filter",
     "CC-BY-4.0", "https://github.com/LDNOOBW", "ldnoobw"),
]

LICENCE_FILE = re.compile(r"(licen[cs]e|copying|notice|unlicense|copyright)", re.I)
NOT_LICENCES = {".rs", ".py", ".toml", ".json", ".html"}
NOT_SHIPPED = {"test", "tests", "test-data", "testing-tools", "examples", "benches", "debian"}


def shipped_crates(target, roots):
    """The crates from a registry that `roots` are built with for `target`."""
    done = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        cwd=ROOT, capture_output=True)
    if done.returncode != 0:
        sys.exit(f"notices: cargo metadata failed:\n{done.stderr.decode(errors='replace')}")
    data = json.loads(done.stdout)
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    todo = [i for i in data["workspace_members"] if packages[i]["name"] in roots]
    if len(todo) != len(roots):
        sys.exit(f"notices: the workspace lacks one of {', '.join(roots)}")
    seen = set()
    while todo:
        package = todo.pop()
        if package in seen:
            continue
        seen.add(package)
        for dep in nodes[package]["deps"]:
            if any(kind["kind"] in (None, "build") for kind in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return {i: packages[i] for i in seen if packages[i]["source"]}


def read(path):
    text = path.read_bytes().decode("utf-8-sig", errors="replace")
    return "\n".join(line.rstrip() for line in text.splitlines()).strip("\n")


def licence_files(folder):
    """The licence files of a crate's source, those of what it carries among them."""
    found = []
    for at, folders, files in os.walk(folder):
        folders[:] = sorted(name for name in folders if name not in NOT_SHIPPED)
        for name in sorted(files):
            path = Path(at) / name
            # egui's fonts have theirs beside them, and some crates have a folder of them,
            # under names of their own.
            named_by_folder = path.parent.name in ("fonts", "LICENSES")
            if (named_by_folder and path.suffix == ".txt") or (LICENCE_FILE.match(name) and path.suffix.lower() not in NOT_LICENCES):
                found.append(path)
    return found


def kept_text(crate):
    """The file in installer/licences for a crate, by the longest name that starts it."""
    starts = [start for start in WITHOUT_A_FILE if crate.startswith(start)]
    return TEXTS / f"{WITHOUT_A_FILE[max(starts, key=len)]}.txt" if starts else None


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: notices.py <file>")
    crates = {}
    with ThreadPoolExecutor() as pool:
        for found in pool.map(lambda item: shipped_crates(*item), SHIPPED.items()):
            crates.update(found)

    # Each thing used, as (name, licence, address), and each text with the names it is for.
    used = []
    texts = {}

    def add(name, licence, address, files):
        used.append((name, licence, address))
        for file in files:
            text = read(file)
            names = texts.setdefault(" ".join(text.split()), (text, []))[1]
            if name not in names:
                names.append(name)

    without = []
    for crate in sorted(crates.values(), key=lambda c: (c["name"], c["version"])):
        folder = Path(crate["manifest_path"]).parent
        files = licence_files(folder)
        if not any(file.parent in (folder, folder / "LICENSES") for file in files):
            kept = kept_text(crate["name"])
            if kept is None:
                without.append(f"{crate['name']} {crate['version']}: {crate['repository']}")
                continue
            files.append(kept)
        address = crate["repository"] or f"https://crates.io/crates/{crate['name']}"
        add(f"{crate['name']} {crate['version']}", crate["license"] or "see its text", address,
            files)
    if without:
        sys.exit("notices: these crates ship no licence file. Put the one in each project's "
                 "repository in installer/licences and name it in WITHOUT_A_FILE in "
                 "scripts/notices.py:\n  " + "\n  ".join(without))
    for name, licence, address, file in OTHERS:
        add(name, licence, address, [TEXTS / f"{file}.txt"])
    for file in sorted(FONTS.glob("*-OFL.txt")) + sorted(FONTS.glob("*-LICENSE.txt")):
        family, _, kind = file.stem.rpartition("-")
        licence = "OFL-1.1" if kind == "OFL" else "Apache-2.0"
        add(f"The font {family}", licence, "https://github.com/google/fonts", [file])

    rule = "=" * 80
    out = [
        "PlaceWright and the software it is made with",
        "",
        "A game made with PlaceWright holds PlaceWright's own programs, and they hold the",
        "software listed here: open source, but for Google's billing library in the Android",
        "app. This file gives their licences. It says nothing of the game itself, whose",
        "terms are its developer's.",
        "",
        "PlaceWright is under the MIT license or the Apache License 2.0, at your option.",
        "https://github.com/PlaceWright/PlaceWright",
        "",
        read(ROOT / "LICENSE-MIT"),
        "",
        "The buttons for signing in with Steam and with Google are the brands of Valve and",
        "of Google, used under their terms and under no licence given here.",
        "",
        rule,
        "What it is made with. The source of each is at the address given.",
        rule,
        "",
    ]
    out += [f"{name}\n    {licence}\n    {address}" for name, licence, address in used]
    for text, names in texts.values():
        out += ["", rule, "The licence of: " + ", ".join(names), rule, "", text]
    path = Path(sys.argv[1])
    path.parent.mkdir(parents=True, exist_ok=True)
    # Windows line ends, as many who read it are on Windows.
    path.write_bytes(("\n".join(out) + "\n").replace("\n", "\r\n").encode("utf-8"))
    print(f"notices: {path}: {len(used)} parts, {len(texts)} texts", file=sys.stderr)


if __name__ == "__main__":
    main()
