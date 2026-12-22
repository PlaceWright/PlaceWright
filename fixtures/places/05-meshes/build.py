"""Builds Meshes.rbxlx: the Baseplate fixture plus models that use custom
meshes and custom textures.

    python build.py <folder of .rbxmx models>

The models are the owner's own, from another of their games; the folder is
that game's `assets` folder. Only what a model file holds is copied: names,
sizes, positions and asset ids. The meshes and images themselves stay on the
owner's account and are fetched by the Assets step.

The layout is fixed by a seeded generator, so a rebuild gives the same file.
"""

import copy
import math
import random
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent / "01-baseplate" / "Baseplate.rbxlx"
OUT = HERE / "Meshes.rbxlx"

# Ground cover, scattered many times over one patch.
GROUND_COVER = [
    "Flora/GroundFernHard", "Flora/GroundFernLady", "Flora/GroundFlowersClover",
    "Flora/GroundFlowersFoxglove", "Flora/GroundFlowersSeaHolly",
    "Flora/GroundFlowersThistle", "Flora/GroundFlowersYarrow",
    "Flora/GroundFlowersYellow", "Flora/GroundLeafSeaKale", "Flora/GroundMeadow",
    "Flora/GroundPebbles1", "Flora/GroundPebbles2", "Flora/GroundPebbles3",
    "Flora/GroundPebbles4", "Flora/GroundTuftMarram", "Flora/GroundTuftOats",
    "Flora/GroundTuftSedge", "Flora/GroundTuftShort",
]
PATCH = (-70.0, -10.0, -40.0, 40.0)  # x from, x to, z from, z to
PATCH_COUNT = 400

# One of each, in rows. Each row is a folder name in Workspace.
ROWS = [
    ("Tools", ["Tools/Axe", "Tools/Hoe", "Tools/Bow", "Tools/BuildingMallet",
               "Tools/FishingRod", "Tools/FancyStoneAxe"]),
    ("Drops", ["Drop/Crate", "Drop/Bucket", "Drop/OakLog", "Drop/ClayPot",
               "Drop/Rock", "Drop/Sack", "Drop/RockPile", "Drop/Tomato1",
               "Drop/WoodenBowl", "Drop/QuernStone"]),
    ("Objects", ["Objects/Chest", "Objects/CarvedTable", "Objects/Loom",
                 "Objects/MarketStall", "Objects/Runestone", "Objects/Forge",
                 "Objects/OakBed", "Objects/PlankChair", "Objects/Beehive"]),
    ("Creatures", ["Creatures/Boar", "Creatures/SheepEwe", "Creatures/Deer",
                   "Creatures/HorseMatureT1", "Creatures/Squirrel",
                   "Creatures/Grouse"]),
    ("Building", ["Building/LogWall", "Building/OakWall", "Building/AshlarWall",
                  "Building/DaubWall", "Building/OakDoor", "Building/LogWindow",
                  "Building/OakStairs", "Building/LogFence",
                  "Building/CarvedStonePillar"]),
    ("Plants", ["Flora/BerryPlant", "Flora/BarleyPlant", "Flora/CabbagePlant",
                "Flora/FlaxPlant", "Flora/Kelp12", "Flora/Eelgrass1"]),
    ("Trees", ["Flora/OakTall1", "Flora/PineScots1", "Flora/BirchDome1",
               "Flora/OakGnarled1", "Flora/PineConicalSnow1"]),
]
# The tree models are stored about 100 studs tall and the game shrinks them
# as it plants them, so this does the same.
SCALE = {"Trees": 0.3}
GROUND_SIZE = 400  # studs along each side of the baseplate
ROW_START_X = 12.0
ROW_START_Z = -40.0
ROW_GAP = 4.0

NOT_PLACED = {"Attachment", "Bone"}  # their CFrame is relative to the parent


def read_cframe(node):
    get = lambda tag: float(node.find(tag).text)
    pos = [get("X"), get("Y"), get("Z")]
    rot = [[get(f"R{r}{c}") for c in range(3)] for r in range(3)]
    return pos, rot


def write_cframe(node, pos, rot):
    for tag, value in zip("XYZ", pos):
        node.find(tag).text = repr(round(value, 5))
    for r in range(3):
        for c in range(3):
            node.find(f"R{r}{c}").text = repr(round(rot[r][c], 7))


def world_frames(item):
    """Every CFrame under `item` that is in world space."""
    found = []
    for sub in item.iter("Item"):
        props = sub.find("Properties")
        if props is None or sub.get("class") in NOT_PLACED:
            continue
        for node in props.findall("CoordinateFrame"):
            if node.get("name") == "CFrame":
                found.append((node, props))
        for node in props.findall("OptionalCoordinateFrame"):
            inner = node.find("CFrame")
            if node.get("name") == "WorldPivotData" and inner is not None:
                found.append((inner, None))
    return found


def bounds(item):
    low = [math.inf] * 3
    high = [-math.inf] * 3
    for node, props in world_frames(item):
        if props is None:
            continue
        size = next((v for v in props.findall("Vector3") if v.get("name") == "size"), None)
        if size is None:
            continue
        half = [float(size.find(t).text) / 2 for t in "XYZ"]
        pos, rot = read_cframe(node)
        for axis in range(3):
            reach = sum(abs(rot[axis][c]) * half[c] for c in range(3))
            low[axis] = min(low[axis], pos[axis] - reach)
            high[axis] = max(high[axis], pos[axis] + reach)
    return low, high


def place(item, offset, yaw=0.0):
    """Turns `item` about the world Y axis, then moves it by `offset`."""
    c, s = math.cos(yaw), math.sin(yaw)
    turn = [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
    for node, _ in world_frames(item):
        pos, rot = read_cframe(node)
        pos = [sum(turn[r][k] * pos[k] for k in range(3)) + offset[r] for r in range(3)]
        rot = [[sum(turn[r][k] * rot[k][col] for k in range(3)) for col in range(3)]
               for r in range(3)]
        write_cframe(node, pos, rot)


def scale(item, factor):
    """Makes `item` `factor` times its size about the world origin."""
    for sub in item.iter("Item"):
        props = sub.find("Properties")
        if props is None:
            continue
        for node in props.findall("Vector3"):
            if node.get("name") == "size":
                for tag in "XYZ":
                    node.find(tag).text = repr(round(float(node.find(tag).text) * factor, 5))
        frames = props.findall("CoordinateFrame") + [
            n.find("CFrame") for n in props.findall("OptionalCoordinateFrame")
            if n.find("CFrame") is not None
        ]
        for node in frames:
            pos, rot = read_cframe(node)
            write_cframe(node, [v * factor for v in pos], rot)


def anchor(item):
    for sub in item.iter("Item"):
        props = sub.find("Properties")
        if props is None:
            continue
        for node in props.findall("bool"):
            if node.get("name") == "Anchored":
                node.text = "true"


class Builder:
    def __init__(self, source):
        self.source = source
        self.loaded = {}
        self.shared = {}
        self.next_ref = 0

    def load(self, name):
        if name not in self.loaded:
            root = ET.parse(self.source / f"{name}.rbxmx").getroot()
            for shared in root.iterfind("SharedStrings/SharedString"):
                self.shared[shared.get("md5")] = (shared.text or "").strip()
            items = root.findall("Item")
            if len(items) != 1:
                raise SystemExit(f"{name}: expected one top item, found {len(items)}")
            self.loaded[name] = items[0]
        return self.copy(self.loaded[name])

    def copy(self, item):
        """A copy with referents no other copy uses."""
        item = copy.deepcopy(item)
        renamed = {}
        for sub in item.iter("Item"):
            renamed[sub.get("referent")] = f"RBXMESH{self.next_ref:08d}"
            sub.set("referent", renamed[sub.get("referent")])
            self.next_ref += 1
        for ref in item.iter("Ref"):
            ref.text = renamed.get(ref.text, "null")
        return item

    def folder(self, name, children):
        folder = ET.Element("Item", {"class": "Folder", "referent": f"RBXMESH{self.next_ref:08d}"})
        self.next_ref += 1
        props = ET.SubElement(folder, "Properties")
        ET.SubElement(props, "string", {"name": "Name"}).text = name
        folder.extend(children)
        return folder


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    builder = Builder(Path(sys.argv[1]))
    folders = []

    rng = random.Random(5)
    cover = []
    for _ in range(PATCH_COUNT):
        item = builder.load(rng.choice(GROUND_COVER))
        x = rng.uniform(PATCH[0], PATCH[1])
        z = rng.uniform(PATCH[2], PATCH[3])
        place(item, [x, 0.0, z], rng.uniform(0.0, math.tau))
        cover.append(item)
    folders.append(builder.folder("GroundCover", cover))

    x = ROW_START_X
    for row_name, names in ROWS:
        z = ROW_START_Z
        widest = 0.0
        row = []
        for name in names:
            item = builder.load(name)
            anchor(item)
            if row_name in SCALE:
                scale(item, SCALE[row_name])
            low, high = bounds(item)
            place(item, [x - low[0], -low[1], z - low[2]])
            z += (high[2] - low[2]) + ROW_GAP
            widest = max(widest, high[0] - low[0])
            row.append(item)
        folders.append(builder.folder(row_name, row))
        print(f"  {row_name}: x {x:.0f} to {x + widest:.0f}, z {ROW_START_Z:.0f} to {z:.0f}")
        x += widest + ROW_GAP * 2

    text = BASE.read_text(encoding="utf-8")
    small = "<X>100</X>\n\t\t\t\t\t<Y>16</Y>\n\t\t\t\t\t<Z>100</Z>"
    if text.count(small) != 1:
        raise SystemExit("the base place has no single 100 by 100 baseplate to widen")
    text = text.replace(small, small.replace("100", str(GROUND_SIZE)))
    body = "".join(ET.tostring(f, encoding="unicode") for f in folders)
    marker = '\t\t<Item class="Camera"'
    if text.count(marker) != 1:
        raise SystemExit("the base place has no single Camera to insert before")
    text = text.replace(marker, body + "\n" + marker)
    shared = "".join(
        f'\t\t<SharedString md5="{md5}">{value}</SharedString>\n'
        for md5, value in sorted(builder.shared.items())
        if f'md5="{md5}"' not in text
    )
    text = text.replace("\t</SharedStrings>", shared + "\t</SharedStrings>")
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"{OUT.name}: {builder.next_ref} instances, {len(builder.shared)} shared strings, "
          f"{len(text.encode('utf-8'))} bytes")


if __name__ == "__main__":
    main()
