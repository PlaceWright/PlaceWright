#!/usr/bin/env python3
"""Has every crate's tests share what `cargo` compiles of other people's crates.

Cargo turns on the features that the crates it is asked for need. Asked for one of ours
(`-p placewright-script`) it turns on fewer than for the whole workspace, and so compiles
hundreds of crates again, ours on top of them included, under other names beside the first.
`crates/unify` names every feature the workspace turns on, and each of our crates has it as a
dev-dependency, so that both come to the same.

    python scripts/unify-features.py           writes crates/unify/Cargo.toml
    python scripts/unify-features.py --check   fails if a crate's tests would compile anything
                                               that those of the workspace do not

Run it after a dependency was added, or had its version or its features changed. What is
turned on differs from one system to another; this is for Windows, where the work is done.
It asks `cargo` what it would build, and builds nothing.
"""
import collections
import concurrent.futures
import glob
import json
import os
import re
import subprocess
import sys

MANIFEST = "crates/unify/Cargo.toml"
ROUNDS = 8


def graph(args):
    # Only Cargo's nightly prints this, or one that is told to act as it. Nothing is compiled.
    env = dict(os.environ, RUSTC_BOOTSTRAP="1")
    asked = ["cargo", "test", "--no-run", "--unit-graph", "-Zunstable-options", *args]
    said = subprocess.run(asked, capture_output=True, text=True, encoding="utf-8", env=env)
    if said.returncode:
        sys.exit(f"unify-features: {' '.join(asked)}\n{said.stderr}")
    return json.loads(said.stdout)["units"]


def package(unit):
    """The name and the version in a package id."""
    path, _, last = unit["pkg_id"].partition("#")
    name, at, version = last.partition("@")
    return (name, version) if at else (path.split("/")[-1], last)


def is_ours(unit):
    return unit["pkg_id"].startswith("path+")


def sides(units):
    """The units that build scripts and procedural macros are made of, and those that the rest
    is. Where there is no difference between them one is both."""

    def is_tool(i):
        return bool({"proc-macro", "custom-build"} & set(units[i]["target"]["kind"]))

    def reached(stack, goes_on):
        seen = set()
        while stack:
            i = stack.pop()
            if i not in seen and goes_on(i):
                seen.add(i)
                stack += [needed["index"] for needed in units[i]["dependencies"]]
        return seen

    tools = [i for i in range(len(units)) if is_tool(i)]
    ours = [i for i, unit in enumerate(units) if is_ours(unit)]
    return reached(tools, lambda _: True), reached(ours, lambda i: not is_tool(i))


def features(units):
    """The features of each crate that is not ours, by whether it is built for the host."""
    host, rest = sides(units)
    found = collections.defaultdict(set)
    for i, unit in enumerate(units):
        if is_ours(unit) or unit["mode"] != "build":
            continue
        kinds = unit["target"]["kind"]
        if "custom-build" in kinds:
            continue
        # A procedural macro is asked for as any crate is.
        is_macro = "proc-macro" in kinds
        if i in host and not is_macro:
            found[(True, *package(unit))] |= set(unit["features"])
        if i in rest or is_macro:
            found[(False, *package(unit))] |= set(unit["features"])
    return found


def names(units):
    """What each unit is called on disk, as far as it matters here: two are the same if all
    that goes into them is."""
    known = {}

    def name(i):
        if i not in known:
            unit = units[i]
            needed = sorted(name(one["index"]) for one in unit["dependencies"])
            parts = (unit["pkg_id"], unit["target"]["name"], unit["target"]["kind"])
            parts += (unit["mode"], unit["platform"], unit["profile"], unit["features"], needed)
            known[i] = hash(repr(parts))
        return known[i]

    return {name(i): unit for i, unit in enumerate(units)}


def each(of):
    """The same of the workspace, and of each of our crates by itself."""
    crates = []
    for path in sorted(glob.glob("crates/*/Cargo.toml")):
        with open(path, encoding="utf-8") as file:
            crates.append(re.search(r'^name = "(.+?)"', file.read(), re.M)[1])
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        whole = pool.submit(lambda: of(graph(["--workspace"])))
        alone = list(pool.map(lambda crate: of(graph(["-p", crate])), crates))
    return whole.result(), dict(zip(crates, alone))


def write(head, wanted):
    tables = collections.defaultdict(list)
    count = collections.Counter((host, name) for host, name, _ in wanted)
    for (host, name, version), on in sorted(wanted.items()):
        version = version.partition("+")[0]
        alone = count[host, name] == 1
        key = name if alone else f"{name}-{version.replace('.', '-')}"
        renamed = "" if alone else f'package = "{name}", '
        table = "build-dependencies" if host else "dependencies"
        if name.startswith(("windows", "arboard", "clipboard-win")):
            table = f"target.'cfg(windows)'.{table}"
        turned_on = ", ".join(f'"{feature}"' for feature in sorted(on))
        tables[table].append(
            f'{key} = {{ {renamed}version = "{version}", default-features = false, '
            f"features = [{turned_on}] }}"
        )
    with open(MANIFEST, "w", encoding="utf-8", newline="\n") as file:
        file.write(head)
        for table in sorted(tables):
            file.write(f"\n[{table}]\n" + "\n".join(tables[table]) + "\n")


def apart():
    whole, alone = each(names)
    count = {crate: [u for k, u in of.items() if k not in whole] for crate, of in alone.items()}
    return {crate: units for crate, units in count.items() if units}


def main():
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    if "--check" not in sys.argv[1:]:
        with open(MANIFEST, encoding="utf-8") as file:
            head = re.split(r"\n\[(?:build-|target\.'cfg\(windows\)'\.)?(?:build-)?dependencies\]", file.read())[0]
        head = head.rstrip("\n") + "\n"
        wanted = {}
        write(head, wanted)
        # Turning one on may have it ask for others.
        for _ in range(ROUNDS):
            whole, alone = each(features)
            more = {
                key: whole[key]
                for of in alone.values()
                for key, on in of.items()
                if on != whole[key] or (key in wanted and wanted[key] != whole[key])
            }
            if not more:
                break
            wanted.update(more)
            write(head, wanted)
    left = apart()
    if left:
        for crate, units in left.items():
            some = sorted({package(unit)[0] for unit in units})
            print(f"unify-features: {crate} alone has {len(units)} compiled again: {', '.join(some[:8])}")
        sys.exit("unify-features: run python scripts/unify-features.py")
    print("unify-features: each crate's tests are made of what the workspace's are")


main()
