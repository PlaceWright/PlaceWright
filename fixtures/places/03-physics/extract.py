"""Writes record/ from the lines recorder.luau printed to a Studio log file.

python extract.py <log file>

Studio's logs are in %LOCALAPPDATA%/Roblox/logs. Of a station recorded more than
once in the log, the last record is kept; files of stations not in the log stay.
"""

import pathlib
import re
import sys

OUT = pathlib.Path(__file__).parent / "record"
PIECE = re.compile(r"RECORD\|([a-z0-9-]+)\|(\d+|end)\|(.*)")

files: dict[str, list[str]] = {}
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    match = PIECE.search(line.rstrip("\r\n"))
    if not match:
        continue
    name, piece, text = match.groups()
    if piece == "0":
        files[name] = []
    if piece == "end":
        if len(files[name]) != int(text):
            sys.exit(f"{name}: {len(files[name])} pieces of {text}")
        continue
    if int(piece) != len(files[name]):
        sys.exit(f"{name}: piece {piece} is out of order")
    files[name].append(text)

OUT.mkdir(exist_ok=True)
for name, pieces in files.items():
    lines = [row for piece in pieces for row in piece.split(";")]
    (OUT / f"{name}.csv").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
print(f"{len(files)} files written to {OUT}")
