"""Makes the terrain material images tile, and writes them at 512 pixels.

    python assets/source/make_terrain_tiles.py <folder of generated images> assets/terrain

Each generated image is 1024 pixels square. Towards its edges it is faded into a copy
of itself shifted by half its size, whose own edges are the middle of the image, so
the result wraps on all four sides with no seam. Needs Pillow and NumPy.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image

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


def main():
    source, target = Path(sys.argv[1]), Path(sys.argv[2])
    target.mkdir(parents=True, exist_ok=True)
    for path in sorted(source.glob("*.png")):
        name = path.stem.rsplit("-", 1)[0]
        made = tile(Image.open(path)).resize((SIZE, SIZE), Image.LANCZOS)
        made.save(target / f"{name}.png", optimize=True)
        print(name)


if __name__ == "__main__":
    main()
