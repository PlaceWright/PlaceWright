#!/usr/bin/env python3
"""Checks that the feature list names every class a game's scripts can come by.

    python3 scripts/check-features.py [--list]

Reads the table of the script API, `crates/classdata/data/api.txt`, and the detail files in
`.claude/docs/features/`. A class counts if a game's script may touch it at all; each must
be named in some detail file, with its state. `--list` prints what is missing with the
members a script may use, and fails no check.
"""

import glob
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
TABLE = os.path.join(ROOT, "crates", "classdata", "data", "api.txt")
DOCS = os.path.join(ROOT, ".claude", "docs", "features")
# The bits of the capabilities no script of a game has; see `api.rs`.
WITHHELD = sum(1 << bit for bit in (0, 1, 2, 3, 4, 59, 60, 61, 62))


def is_open(needs):
    return needs != "-" and int(needs, 16) & WITHHELD == 0


def classes():
    """Each class a game's script may touch, with the members it may use."""
    found, members = {}, None
    with open(TABLE, encoding="utf-8") as file:
        for line in file:
            field = line.rstrip("\n").split("\t")
            if field[0] == "C":
                members = []
                if is_open(field[4]):
                    found[field[1]] = members
            elif field[0] == "P" and "r" in field[2] and is_open(field[4]):
                members.append(field[1])
            elif field[0] == "M" and is_open(field[4]):
                members.append(field[1])
            elif field[0] == "E" and is_open(field[2]):
                members.append(field[1])
    return found


def main():
    named = set()
    for path in glob.glob(os.path.join(DOCS, "*.md")):
        if os.path.basename(path) != "index.md":
            with open(path, encoding="utf-8") as file:
                named.update(re.findall(r"\w+", file.read()))
    found = classes()
    missing = {name: members for name, members in found.items() if name not in named}
    if "--list" in sys.argv[1:]:
        for name, members in sorted(missing.items()):
            print(name, "-", " ".join(members) or "nothing a script may use")
        return 0
    for name in sorted(missing):
        print(f"check-features: no file in .claude/docs/features/ names {name}", file=sys.stderr)
    if missing:
        return 1
    print(f"check-features: all {len(found)} classes are named", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
