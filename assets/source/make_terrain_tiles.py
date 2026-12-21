"""Makes the terrain material images tile, and writes them at 512 pixels.

    python assets/source/make_terrain_tiles.py <folder of generated images> assets/terrain

Each generated image is 1024 pixels square. Towards its edges it is faded into a copy
of itself shifted by half its size, whose own edges are the middle of the image, so
the result wraps on all four sides with no seam. Its colours are then scaled so that
its average is the material's default colour in `Terrain.MaterialColors`: the renderer
tints an image by a place's colour over the default, so a place's colour is what shows.
Cracked lava is left as it is, since its default colour is that of its cracks alone.
Needs Pillow and NumPy.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image

# The default of `Terrain.MaterialColors`, as a new place saved from Studio holds it.
COLOURS = {
    "grass": 0x6F7E3E, "slate": 0x585956, "concrete": 0x989898, "brick": 0x8A6149,
    "sand": 0xCFCBA7, "woodplanks": 0xAC946C, "rock": 0x636466, "glacier": 0xDDE4E5,
    "snow": 0xEBFDFF, "sandstone": 0x947C5F, "mud": 0x797062, "basalt": 0x4B4A4A,
    "ground": 0x8C8268, "asphalt": 0x505454, "cobblestone": 0x868676, "ice": 0xCCD2DF,
    "leafygrass": 0x6A8640, "salt": 0xFFFFFE, "limestone": 0xFFF3C0, "pavement": 0x8F9087,
}
MARGIN = 0.22  # The share of the image, from each edge, over which the fade runs.
SIZE = 512


def ramp(n):
    x = (np.arange(n) + 0.5) / n
    edge = np.minimum(x, 1.0 - x) / MARGIN
    t = np.clip(edge, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def tile(image):
    a = np.asarray(image.convert("RGB"), dtype=np.float32)
    h, w, _ = a.shape
    shifted = np.roll(a, (h // 2, w // 2), axis=(0, 1))
    weight = np.outer(ramp(h), ramp(w))[..., None]
    # A plain mix dulls the image where both halves show; mixing about the mean with
    # weights that keep the variance holds the contrast.
    mean = a.mean(axis=(0, 1), keepdims=True)
    norm = np.sqrt(weight**2 + (1.0 - weight) ** 2)
    out = mean + ((a - mean) * weight + (shifted - mean) * (1.0 - weight)) / norm
    return Image.fromarray(np.clip(out + 0.5, 0, 255).astype(np.uint8))


def recolour(image, name):
    if name not in COLOURS:
        return image
    a = np.asarray(image, dtype=np.float32)
    want = np.array([(COLOURS[name] >> s) & 0xFF for s in (16, 8, 0)], dtype=np.float32)
    # Bright materials are scaled towards white from below, so nothing clips.
    mean = a.mean(axis=(0, 1))
    out = np.where(want >= mean, 255.0 - (255.0 - a) * (255.0 - want) / np.maximum(255.0 - mean, 1.0), a * want / np.maximum(mean, 1.0))
    return Image.fromarray(np.clip(out + 0.5, 0, 255).astype(np.uint8))


def main():
    source, target = Path(sys.argv[1]), Path(sys.argv[2])
    target.mkdir(parents=True, exist_ok=True)
    for path in sorted(source.glob("*.png")):
        name = path.stem.rsplit("-", 1)[0]
        made = recolour(tile(Image.open(path)).resize((SIZE, SIZE), Image.LANCZOS), name)
        made.save(target / f"{name}.png", optimize=True)
        print(name)


if __name__ == "__main__":
    main()
