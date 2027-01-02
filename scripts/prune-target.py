#!/usr/bin/env python3
"""Deletes from a build folder what newer builds took the place of.

    python scripts/prune-target.py [--dry-run] [<target folder>...]

Cargo names what it compiles by all that went into it, and never deletes what has another name
since: after a dependency's version, a feature or a setting changed, the old files stay. This
keeps the newest two of each and deletes the rest, so that the next build still has nothing to
do over. It also deletes the files tests left. A folder that is being built in is left alone;
whether tests run from it nobody can tell, so run this only where none do.
"""
import collections
import contextlib
import json
import os
import re
import shutil
import sys

# The programs of a crate are built with the features of its tests and without them.
KEPT = 2
HASHED = re.compile(r"-([0-9a-f]{16})(?:\.|$)")
# What tests write: each makes its own again.
LEFT_BY_TESTS = ("tmp", "test-files")


@contextlib.contextmanager
def held(folder):
    """Cargo's own lock of a build folder, or nothing if somebody has it."""
    with open(os.path.join(folder, ".cargo-lock"), "a+b") as file:
        try:
            if os.name == "nt":
                import msvcrt

                file.seek(0)
                msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl

                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            yield False
            return
        try:
            yield True
        finally:
            if os.name == "nt":
                file.seek(0)
                msvcrt.locking(file.fileno(), msvcrt.LK_UNLCK, 1)


def size(path):
    if not os.path.isdir(path) or os.path.islink(path):
        return os.lstat(path).st_size
    return sum(size(entry.path) for entry in os.scandir(path))


def delete(path, is_dry):
    """Deletes a file or a folder, and gives how large it was."""
    try:
        was = size(path)
        if not is_dry:
            shutil.rmtree(path) if os.path.isdir(path) else os.remove(path)
        return was
    except OSError:
        # It runs, or is open. The next time has it.
        return 0


def old_hashes(folder):
    """The names of what was built and has enough newer ones of its kind."""
    builds = collections.defaultdict(list)
    for made in os.scandir(os.path.join(folder, ".fingerprint")):
        found = HASHED.search(made.name)
        if not found:
            continue
        for file in os.scandir(made.path):
            if not file.name.endswith(".json"):
                continue
            try:
                with open(file.path, encoding="utf-8") as text:
                    said = json.load(text)
            except (OSError, ValueError):
                continue
            # All but what it was built on: those alike in this stand for each other.
            fields = ("profile", "features", "path", "compile_kind")
            kind = (made.name[: found.start()], file.name, *(str(said.get(f)) for f in fields))
            builds[kind].append((file.stat().st_mtime, found[1]))
    every, kept = set(), set()
    for made in builds.values():
        every |= {name for _, name in made}
        kept |= {name for _, name in sorted(made, reverse=True)[:KEPT]}
    return every - kept


def prune(folder, is_dry):
    with held(folder) as is_held:
        if not is_held:
            print(f"prune-target: {folder} is being built in, left as it is")
            return None
        old = old_hashes(folder)
        freed = 0
        for part in (".fingerprint", "deps", "build", "examples"):
            part = os.path.join(folder, part)
            for entry in list(os.scandir(part)) if os.path.isdir(part) else []:
                found = HASHED.search(entry.name)
                if found and found[1] in old:
                    freed += delete(entry.path, is_dry)
        return freed


def main():
    asked = [word for word in sys.argv[1:] if word != "--dry-run"]
    is_dry = "--dry-run" in sys.argv[1:]
    here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target")
    for target in asked or [os.path.normpath(here)]:
        freed, is_busy = 0, False
        for folder, inside, _ in os.walk(target):
            if ".fingerprint" in inside:
                gone = prune(folder, is_dry)
                is_busy |= gone is None
                freed += gone or 0
                inside.clear()
            elif folder.count(os.sep) - target.count(os.sep) >= 3:
                inside.clear()
        for left in () if is_busy else LEFT_BY_TESTS:
            left = os.path.join(target, left)
            for entry in list(os.scandir(left)) if os.path.isdir(left) else []:
                freed += delete(entry.path, is_dry)
        would = "would free" if is_dry else "freed"
        print(f"prune-target: {would} {freed / 1e9:.1f} GB of {target}")


main()
