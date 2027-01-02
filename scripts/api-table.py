#!/usr/bin/env python3
"""Writes the table of the script API that `ReflectionService` answers from.

    python3 scripts/api-table.py Full-API-Dump.json 0.751.0

Reads the public API dump and `crates/classdata/data/observed.txt`, and writes
`crates/classdata/data/api.txt`, which `crates/classdata/src/api.rs` reads. The dump must
be of the version the bundled reflection database is of, which is the second argument.

What the dump leaves out is in `observed.txt`, seen by asking `ReflectionService` itself in
Studio with every capability. Its lines, by their first word:

    class NAME saved|- CAPABILITIES|- [MESSAGE]   a class the service knows
    content CLASS.PROPERTY KIND                   the kind of asset a content property names
    parallel CLASS.PROPERTY                       may be read in parallel
    unsaved CLASS.PROPERTY                        not serialized, though the dump has it so
    silent CLASS.MEMBER                           deprecated, with no message
    bit CAPABILITY N                              its bit in a set of them
    needs CLASS.MEMBER read|write|use CAPABILITIES what a member needs, where the dump is off
    list CLASS.METHOD CLASS                       what the list a method gives is of
    property CLASS.METHOD                         its text argument is a property's name
    first|last CLASS NAMES                        members out of the order of their names
"""

import json
import os
import re
import sys

DATA = os.path.join(os.path.dirname(__file__), "..", "crates", "classdata", "data")

# What a level of security is as a capability. A member of the last is closed to all.
SECURITY = {
    "None": [],
    "LocalUserSecurity": ["LocalUser"],
    "PluginSecurity": ["Plugin"],
    "RobloxScriptSecurity": ["RobloxScript"],
    "RobloxSecurity": ["RobloxEngine"],
    "WritePlayerSecurity": ["WritePlayer"],
    "NotAccessibleSecurity": None,
}

# An older name of a capability, and the one it is now.
SAME = {"AssetRequire": "LoadUnownedAsset", "Avatar": "AvatarAppearance"}

# The engine's name of a type and what a script sees it as, where they are not the dump's
# name twice. `-` is a type no script sees.
TYPES = {
    "bool": "bool boolean",
    "string": "string string",
    "null": "Void -",
    "Function": "WeakFunctionRef Function",
    "Function?": "WeakFunctionRef Function?",
    "Array": "ValueArray table",
    "Dictionary": "ValueTable table",
    "Map": "ValueMap Map",
    "Tuple": "Tuple ...",
    "CFrame": "CoordinateFrame CFrame",
    "CoordinateFrame": "CoordinateFrame CFrame",
    "ContentId": "ContentId string",
    "OptionalCoordinateFrame": "OptionalCoordinateFrame CFrame",
    "ProtectedString": "ProtectedString string",
    "RBXScriptConnection": "Connection Connection",
    "RBXScriptSignal": "EventInstance EventInstance",
    "Rect": "Rect2D Rect",
    "Region3int16": "Region3Int16 Region3int16",
    "Vector3int16": "Vector3Int16 Vector3int16",
    "buffer": "Buffer buffer",
}
TYPES.update({name: name + " number" for name in ("int", "int64", "float", "double")})
UNSEEN = """AdReward AnimTrackMetadata AnimTrackPlayState AnimTrackWeight AssetContentMap BinaryString
CSGPropertyData CollectionHandle Color3uint8 FacsReplicationData NetAssetRef OpenCloudModel
ReplicationPV ScopedInstanceIdentity SharedString SystemAddress UniqueId User ValueCurveKey
Variant WebViewParams""".split()


def read_observed():
    found = {}
    with open(os.path.join(DATA, "observed.txt"), encoding="utf-8") as file:
        for line in file.read().splitlines():
            kind, name, *rest = line.split(" ")
            found.setdefault(kind, {})[name] = rest
    return found


def main():
    with open(sys.argv[1], encoding="utf-8") as file:
        dump = json.load(file)
    observed = read_observed()
    bits = {name: 1 << int(bit) for name, (bit,) in observed["bit"].items()}

    def mask(names):
        """The set as a number in hexadecimal, or `-` for what nothing may do."""
        if names is None:
            return "-"
        total = 0
        for name in names:
            total |= bits[SAME.get(name, name)]
        return format(total, "x")

    def saw(kind, owner, name):
        return observed.get(kind, {}).get(owner + "." + name)

    def needs(owner, name, does, security, capabilities):
        seen = saw("needs", owner, name)
        if seen and seen[0] == does:
            return mask(seen[1].split(","))
        level = SECURITY[security]
        return mask(None if level is None else level + (capabilities or []))

    def message(owner, member):
        """What is said of a deprecated member: `-` for one that is not."""
        tags = member.get("Tags", [])
        if "Deprecated" not in tags or saw("silent", owner, member["Name"]) is not None:
            return "-"
        for tag in tags:
            if isinstance(tag, dict) and "PreferredDescriptorName" in tag:
                return "=" + tag["PreferredDescriptorName"]
        return ""

    def type_text(of, of_property=False, listed=None):
        category, name = of["Category"], of["Name"]
        if category == "Enum":
            return "Enum EnumItem" + ("" if name.endswith("?") else " " + name)
        if category == "Class":
            if of_property:
                return "RefType Instance " + name
            return "Object Object " + name if is_object(name) else "Instance Instance " + name
        if name == "Instances":
            return "Instances Instances" + (" " + listed if listed else "")
        bare = name.rstrip("?")
        if bare in UNSEEN:
            return bare + " -"
        if name in TYPES or bare in TYPES:
            return TYPES.get(name) or TYPES[bare]
        return bare + " " + name

    classes = {c["Name"]: c for c in dump["Classes"]}

    def is_object(name):
        """Whether a class is of the objects that are no instances."""
        while name in classes:
            if name == "Instance":
                return False
            name = classes[name]["Superclass"]
        return True

    def parameters(owner, member):
        out = []
        for given in member["Parameters"]:
            text = type_text(given["Type"])
            if saw("property", owner, member["Name"]) is not None:
                text = "Property Property"
            default = given.get("Default")
            if default is not None and (default != "nil" or given["Type"]["Name"] == "Dictionary"):
                text += "=" + ("{}" if default == "nil" else re.sub(r"Params\{.*", "Params", default))
            out.append(given["Name"] + " " + text)
        return out

    def in_order(owner, members):
        names = observed.get("first", {}).get(owner, [""])[0].split(",")
        after = observed.get("last", {}).get(owner, [""])[0].split(",")

        def place(member):
            name = member["Name"]
            if name in names:
                return (0, names.index(name), name)
            return (2, after.index(name), name) if name in after else (1, 0, name)

        return sorted(members, key=place)

    lines = ["V\t" + sys.argv[2]]
    for name in sorted(observed["class"]):
        saved, needed, *said = observed["class"][name]
        about = classes.get(name)
        if about is None:
            sys.exit(name + " is not in the dump: is it the full dump of the right version?")
        tags = about.get("Tags", [])
        how = "g" if "Service" in tags else "-" if "NotCreatable" in tags else "n"
        flags = ("s" if saved == "saved" else "-") + how
        parent = about["Superclass"] if about["Superclass"] in classes else "-"
        needed = mask([] if needed == "-" else needed.split(","))
        text = " ".join(said) if said else "-"
        lines.append("\t".join(["C", name, parent, flags, needed, "" if text == "." else text]))
        for member in in_order(name, about["Members"]):
            tags = member.get("Tags", [])
            kind, own = member["MemberType"], member["Name"]
            security, capabilities = member["Security"], member.get("Capabilities") or {}
            if kind == "Property":
                saves = member["Serialization"]["CanLoad"] and member["Serialization"]["CanSave"]
                flags = "s" if saves and saw("unsaved", name, own) is None else "-"
                flags += "p" if saw("parallel", name, own) is not None else "-"
                flags += "-" if "NotScriptable" in tags else "r"
                flags += "-" if {"NotScriptable", "ReadOnly"} & set(filter(is_text, tags)) else "w"
                flags += "u" if member["ThreadSafety"] == "Unsafe" else ""
                lines.append("\t".join([
                    "P", own, flags, type_text(member["ValueType"], of_property=True),
                    needs(name, own, "read", security["Read"], capabilities.get("Read")),
                    needs(name, own, "write", security["Write"], capabilities.get("Write")),
                    member["Category"], (saw("content", name, own) or ["-"])[0],
                    message(name, member),
                ]))
            elif kind == "Function":
                gives = member["ReturnType"]
                gives = gives[0] if isinstance(gives, list) else gives
                flags = "y" if "Yields" in tags else "-"
                flags += "p" if member["ThreadSafety"] == "Safe" else "-"
                flags += "e" if member.get("ReleaseState") == "Ephemeral" else "-"
                listed = (saw("list", name, own) or ["Instance"])[0]
                lines.append("\t".join([
                    "M", own, flags, type_text(gives, listed=listed),
                    needs(name, own, "use", security, capabilities), message(name, member),
                    *parameters(name, member),
                ]))
            elif kind == "Event":
                lines.append("\t".join([
                    "E", own, needs(name, own, "use", security, capabilities),
                    message(name, member), *parameters(name, member),
                ]))
            elif kind == "Callback":
                lines.append("\t".join([
                    "K", own, needs(name, own, "use", security, capabilities),
                ]))
    path = os.path.join(DATA, "api.txt")
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        file.write("\n".join(lines) + "\n")
    print(len(lines) - 1, "lines in", os.path.normpath(path))


def is_text(tag):
    return isinstance(tag, str)


if __name__ == "__main__":
    main()
