#!/usr/bin/env python3
"""Checks the relative links in every Markdown file git tracks.

Each link's file must exist, and a `#anchor` on a Markdown file must name one of
its headings, by GitHub's rules: the heading's text in lower case, with
everything but letters, digits, spaces, hyphens and underscores removed, and
spaces made hyphens; a repeated heading gets `-1`, `-2` and so on. An `id` or
`name` in the file's HTML counts too. Prints each broken link and fails if any.

Run from anywhere in the repo: python3 scripts/check-links.py
"""

import os
import re
import subprocess
import sys
import unicodedata
from urllib.parse import unquote

FENCE = re.compile(r"^\s{0,3}(`{3,}|~{3,})")
HEADING = re.compile(r"^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$")
INLINE_LINK = re.compile(r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\(\s*<?([^)\s>]*)>?(?:\s+\"[^\"]*\")?\s*\)")
REF_DEF = re.compile(r"^\s{0,3}\[[^\]]+\]:\s*<?(\S+?)>?(?:\s+.*)?$")
CODE_SPAN = re.compile(r"(`+)(.+?)\1")
HTML_ID = re.compile(r"""<[^>]+\b(?:id|name)\s*=\s*["']([^"']+)["']""")


def slug(text):
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)  # a link reads as its text
    text = re.sub(r"<[^>]+>", "", text)  # HTML tags
    text = text.replace("`", "").replace("*", "")
    kept = []
    for c in text.lower():
        if c.isalnum() or c in " -_" or unicodedata.category(c).startswith("M"):
            kept.append(c)
    return "".join(kept).replace(" ", "-")


def lines_outside_code(text):
    """Yields (line number, line) for lines not inside fenced code."""
    fence = None
    for number, line in enumerate(text.split("\n"), 1):
        m = FENCE.match(line)
        if m:
            mark = m.group(1)
            if fence is None:
                fence = mark
            elif mark[0] == fence[0] and len(mark) >= len(fence):
                fence = None
            continue
        if fence is None and not line.startswith("    "):
            yield number, line


_anchors = {}


def anchors(path):
    if path not in _anchors:
        found = set()
        counts = {}
        with open(path, encoding="utf-8") as f:
            text = f.read()
        for _, line in lines_outside_code(text):
            m = HEADING.match(line)
            if m:
                s = slug(m.group(2))
                n = counts.get(s, 0)
                counts[s] = n + 1
                found.add(s if n == 0 else f"{s}-{n}")
            for a in HTML_ID.findall(line):
                found.add(a)
        _anchors[path] = found
    return _anchors[path]


def main():
    root = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
    ).stdout.strip()
    os.chdir(root)
    files = subprocess.run(
        ["git", "ls-files", "-z", "--", "*.md"], capture_output=True, text=True, check=True
    ).stdout.split("\0")
    files = [f for f in files if f and os.path.isfile(f)]
    broken = []
    for source in files:
        with open(source, encoding="utf-8") as f:
            text = f.read()
        for number, line in lines_outside_code(text):
            line = CODE_SPAN.sub("", line)
            targets = INLINE_LINK.findall(line)
            m = REF_DEF.match(line)
            if m:
                targets.append(m.group(1))
            for target in targets:
                if not target or re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", target) or target.startswith("//"):
                    continue  # a URL, or an empty link
                path, _, anchor = target.partition("#")
                path = unquote(path)
                if path:
                    if path.startswith("/"):
                        resolved = os.path.normpath(path.lstrip("/"))
                    else:
                        resolved = os.path.normpath(os.path.join(os.path.dirname(source), path))
                    if not os.path.exists(resolved):
                        broken.append(f"{source}:{number}: {target}: no such file")
                        continue
                else:
                    resolved = source
                if anchor and resolved.endswith(".md") and os.path.isfile(resolved):
                    if unquote(anchor).lower() not in anchors(resolved):
                        broken.append(f"{source}:{number}: {target}: no such heading")
    for b in broken:
        print(b)
    if broken:
        print(f"check-links: {len(broken)} broken link(s) in {len(files)} files", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
