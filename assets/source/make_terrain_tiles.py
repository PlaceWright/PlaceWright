"""Makes the terrain material images: a colour, a normal and a roughness image for each.

    python assets/source/make_terrain_tiles.py <generated images> assets/terrain [names...]

The folder holds the images generated from `terrain/<name>-<seed>.json`, as `<name>-<seed>.png`
at 1024 pixels square. Each material below names the image it starts from, or a pattern drawn
here in code; brick, pavement and wood planks are laid out in code so their joints are straight,
tile exactly and have the size measured in studs, and each brick, paver or plank takes its
surface from a generated close-up at a place of its own. One tile spans 16 studs, so a 512 pixel
image holds 32 pixels to a stud.

For each material:

1. **Tiling.** A generated image is cropped to `crop` of its width, to set the size of its
   features in studs, then faded towards its left and right edges into a copy of itself
   shifted by half its width, and the same again down, so it wraps with no seam: each copy's
   own seam lies in the middle, where that pass keeps none of the copy. With `repeat` n, the
   tile holds the result n times across, for features too large to crop down. A pattern
   tiles by construction.
2. **Colour.** In linear light, each pixel's ratio to the image's mean is taken in logarithms:
   its widest patches, a Gaussian of `flatten_size` studs, are taken out by `flatten`, so the
   tile does not show as one blotch repeating; its colour about its brightness is scaled by
   `saturation`; and the whole is scaled so the brightness of the result has the standard
   deviation `contrast`, in sRGB levels of 255, or by `gain` where `contrast` is None. The
   result is the material's target colour times those ratios: `mean`, an sRGB colour, or
   where it is not given the default of `Terrain.MaterialColors` with its colour about its
   brightness scaled by `tone`, times `bright`. Each `mean` is one number set until our
   swatch, drawn from the camera Studio's was seen from in a playtest, came out as bright and
   as warm as Studio's; the renderer tints an image by a place's colour over the default, so
   a place's colour still carries. Light ends are rolled off softly, not clipped. With
   `glow`, what is redder than green, the cracked lava's cracks, is spread by `glow_size`
   studs and laid over in the material's default colour.
   The image is saved at 512 pixels; one over LIMIT bytes has its finest speckle softened
   only as far as it takes to fit.
3. **Height.** The brightness of the colour image, or for a pattern its own height (joints
   low, faces high, bevelled at their edges) plus the brightness of its surface, with the
   widest patches taken out, stands for height; `relief` is how many studs its range spans.
4. **Normal.** The slope of that height across one pixel, with the image wrapping, gives the
   normal, averaged to 256 pixels and made unit again: `<name>-normal.png`, RGB, X to the
   right of the image in red and Y up the image in green (rows run down, so this is the
   OpenGL convention), out of the face in blue, each as 0.5 + 0.5 times the unit normal's
   part.
5. **Roughness.** `<name>-roughness.png`, 256 pixels, one grey channel: `rough` at the mean,
   less `rough_by` times the height above its mean, so crowns that wear smooth read smoother
   and hollows rougher.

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
    "crackedlava": 0xFF1843,
}

# What each material starts from and how it is shaped. `source` is a generated image's stem;
# `pattern` one drawn here; `crop` the share of the generated image kept; the rest as in the
# notes above. Contrast is in sRGB levels of 255; relief in studs; sizes in studs.
BASE = dict(crop=1.0, repeat=1, flatten=0.6, flatten_size=4.0, saturation=0.8, contrast=22.0,
            gain=1.0, glow=0.0, glow_size=0.03, bright=0.92, tone=0.9, relief=0.15, rough=0.85,
            rough_by=0.2)
MATERIALS = {
    "grass": dict(source="grass-21", flatten=0.3, saturation=0.6, contrast=20.0, mean=0x66724A,
                  relief=0.12, rough=0.9),
    "sand": dict(source="sand-23", repeat=2, contrast=11.0, mean=0xB7B59A, relief=0.06, rough=0.9),
    "rock": dict(source="rock-22", contrast=26.0, relief=0.4, rough=0.8, mean=0x626466),
    "ground": dict(source="ground-22", crop=0.5, contrast=18.0, mean=0x6B6756, relief=0.15,
                   rough=0.9),
    "leafygrass": dict(source="leafygrass3-42", saturation=0.4, contrast=16.0, mean=0x606E49,
                       relief=0.12, rough=0.9),
    "snow": dict(source="snow-22", contrast=7.0, mean=0xD7EAEF, relief=0.05, rough=0.75),
    "mud": dict(source="mud2-42", contrast=14.0, mean=0x605D57, relief=0.15, rough=0.7,
                rough_by=0.4),
    "slate": dict(source="slate-23", crop=0.85, flatten=0.8, contrast=10.0, relief=0.25,
                  rough=0.65, mean=0x5E6062),
    "sandstone": dict(source="sandstone-22", crop=0.6, contrast=20.0, mean=0x9C8770, relief=0.2,
                      rough=0.85),
    "limestone": dict(source="limestone-22", contrast=10.0, mean=0xF1E7B7, relief=0.15, rough=0.8),
    "basalt": dict(source="basalt-22", contrast=18.0, mean=0x474A4B, relief=0.3, rough=0.75),
    "asphalt": dict(source="asphalt-22", contrast=16.0, mean=0x6D7171, relief=0.06, rough=0.85),
    "concrete": dict(source="concrete-23", crop=0.85, contrast=10.0, bright=0.88, relief=0.06,
                     rough=0.8),
    "ice": dict(source="ice-23", contrast=9.0, mean=0xB9C3D5, relief=0.05, rough=0.15,
                rough_by=0.3),
    "glacier": dict(source="glacier-23", contrast=11.0, mean=0xC2CED4, relief=0.08, rough=0.35,
                    rough_by=0.4),
    "salt": dict(source="salt-23", contrast=8.0, bright=0.88, relief=0.05, rough=0.6),
    "crackedlava": dict(source="crackedlava3-52", crop=0.75, saturation=0.1, contrast=None,
                        glow=3.5, mean=0x434248, relief=0.3, rough=0.7),
    "cobblestone": dict(source="cobblestone-23", contrast=22.0, mean=0x87887A, relief=0.3,
                        rough=0.75),
    "brick": dict(pattern="brick", detail="brickface-23", contrast=None, mean=0x967464, relief=0.2,
                  rough=0.85),
    "pavement": dict(pattern="pavement", detail="paverface-22", contrast=None, mean=0x91928C,
                     relief=0.12, rough=0.8),
    "woodplanks": dict(pattern="woodplanks", detail="woodface-22", contrast=None, mean=0x8B7B5F,
                       relief=0.1, rough=0.75),
    # Steep faces: written to `sides/<name>.png` and its maps. Grass's is leafy grass's too.
    "grass-side": dict(source="leafygrass-side2-52", saturation=0.6, contrast=12.0, mean=0x575448,
                       relief=0.3, rough=0.9),
    "sand-side": dict(source="sand-side-62", contrast=11.0, mean=0xB4AD90, relief=0.12, rough=0.9),
    "glacier-side": dict(source="glacier-side-62", contrast=11.0, mean=0x6E8B99, relief=0.2,
                         rough=0.35, rough_by=0.3),
    "sandstone-side": dict(source="sandstone-side3-71", repeat=2, contrast=14.0, mean=0x7B6A52,
                           relief=0.3, rough=0.85),
    "asphalt-side": dict(source="asphalt-side2-61", contrast=17.0, mean=0x4F4C3E, relief=0.15,
                         rough=0.9),
    "ice-side": dict(source="ice-side4-73", contrast=13.0, mean=0xA2C3D4, relief=0.3, rough=0.3,
                     rough_by=0.3),
    "pavement-side": dict(pattern="mossypavement", detail="paverface-22", moss="mossface-62",
                          contrast=10.0, mean=0x716D4F, relief=0.12, rough=0.85),
}

SIZE = 512
MAP = 256  # The normal and roughness images' size: their detail is broader than the colour's.
WORK = 1024
LIMIT = 520_000  # Bytes a colour image may take; finer speckle is softened until it fits.
STUDS = 16.0
MARGIN = 0.22  # The share of the image, from each edge, over which the tiling fade runs.
LUMA = np.array([0.2126, 0.7152, 0.0722])


def to_linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def blur(a, sigma):
    """A Gaussian blur of `sigma` pixels that wraps at the edges, on each channel."""
    h, w = a.shape[:2]
    fy = np.fft.fftfreq(h)[:, None]
    fx = np.fft.fftfreq(w)[None, :]
    kernel = np.exp(-2.0 * (np.pi * sigma) ** 2 * (fx * fx + fy * fy))
    if a.ndim == 3:
        kernel = kernel[..., None]
    return np.real(np.fft.ifft2(np.fft.fft2(a, axes=(0, 1)) * kernel, axes=(0, 1)))


def noise(n, size, seed):
    """Noise that wraps, its bumps about `size` pixels across, scaled to a deviation of 1."""
    rng = np.random.default_rng(seed)
    a = blur(rng.standard_normal((n, n)), size / 2.5)
    return (a - a.mean()) / (a.std() + 1e-9)


def ramp(n):
    x = (np.arange(n) + 0.5) / n
    t = np.clip(np.minimum(x, 1.0 - x) / MARGIN, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def tile(a):
    """Fades an image into itself shifted by half, across and then down, so it wraps on all
    four sides. Each pass's copy has its seam in the middle, where the pass keeps none of it."""
    mean = a.mean(axis=(0, 1), keepdims=True)
    for axis in (1, 0):
        n = a.shape[axis]
        shifted = np.roll(a, n // 2, axis=axis)
        weight = ramp(n)[:, None, None] if axis == 0 else ramp(n)[None, :, None]
        # Mixing about the mean with weights that keep the variance holds the contrast.
        norm = np.sqrt(weight**2 + (1.0 - weight) ** 2)
        a = mean + ((a - mean) * weight + (shifted - mean) * (1.0 - weight)) / norm
    return a


def load(folder, stem, crop=1.0):
    image = Image.open(folder / f"{stem}.png").convert("RGB")
    if crop < 1.0:
        side = int(image.width * crop)
        left = (image.width - side) // 2
        image = image.crop((left, left, left + side, left + side))
    image = image.resize((WORK, WORK), Image.LANCZOS)
    return np.asarray(image, dtype=np.float64) / 255.0


def hexcolour(value):
    return np.array([(value >> s) & 0xFF for s in (16, 8, 0)], dtype=np.float64) / 255.0


# Patterns. Each gives a colour in sRGB from 0 to 1 and a height from 0 to 1, at WORK pixels
# to 16 studs, that tile.

PX = WORK / STUDS  # Pixels to a stud while working.


def surface(detail, ids, local_x, local_y, seed):
    """The brightness of a generated close-up about its mean, at a place of each element's own."""
    rng = np.random.default_rng(seed)
    count = int(ids.max()) + 1
    ox = rng.integers(0, WORK, count)
    oy = rng.integers(0, WORK, count)
    lum = detail @ LUMA
    lum = lum - blur(lum, PX * 1.5)
    sx = (local_x.astype(np.int64) + ox[ids]) % WORK
    sy = (local_y.astype(np.int64) + oy[ids]) % WORK
    return lum[sy, sx] / (lum.std() + 1e-9)


def element_tones(count, seed, spread, odd_share, odd_shift):
    """A colour scale for each element: most near 1, a few shifted further."""
    rng = np.random.default_rng(seed)
    shade = 1.0 + rng.normal(0.0, spread, (count, 1))
    tones = shade * (1.0 + rng.normal(0.0, spread * 0.25, (count, 3)))
    odd = rng.random(count) < odd_share
    tones[odd] *= np.array(odd_shift)
    return tones


def bevel(edge, joint, width):
    """Height across a joint: 0 in it, rising over `width` pixels to 1 on the face."""
    t = np.clip((edge - joint / 2) / width, 0.0, 1.0)
    return np.sqrt(t)


def brick(detail):
    """Running bond: bricks 1 stud long and half a stud high with their mortar, 16 to a course."""
    y, x = np.mgrid[0:WORK, 0:WORK].astype(np.float64)
    bw, bh = PX * 1.0, PX * 0.5
    row = np.floor(y / bh).astype(np.int64)
    shifted = (x + (row % 2) * bw / 2) % WORK
    col = np.floor(shifted / bw).astype(np.int64)
    lx, ly = shifted - col * bw, y - row * bh
    ids = (row * 64 + col).astype(np.int64)
    ragged = noise(WORK, PX * 0.08, 3) * 0.6
    edge = np.minimum(np.minimum(lx, bw - lx), np.minimum(ly, bh - ly)) + ragged
    joint = PX * 0.07
    face = bevel(edge, joint, PX * 0.06)
    grain = surface(detail, ids, lx, ly, 4)
    tones = element_tones(int(ids.max()) + 1, 5, 0.08, 0.1, [0.82, 0.78, 0.8])
    brick_colour = np.array([0.56, 0.36, 0.27]) * tones[ids]
    brick_colour = brick_colour * (1.0 + 0.10 * grain[..., None])
    brick_colour *= (1.0 + 0.08 * noise(WORK, PX * 0.8, 6))[..., None]
    mortar = np.array([0.57, 0.53, 0.49]) * (1.0 + 0.06 * noise(WORK, PX * 0.1, 7))[..., None]
    colour = mortar + (brick_colour - mortar) * face[..., None]
    height = 0.25 + 0.75 * face + 0.05 * grain * face
    return colour, height


def herringbone_cells(n):
    """For each cell of an n by n grid, n a multiple of 4: its domino's id, its first cell and
    whether it lies along X. Dominoes two cells by one sit in herringbone, repeating every 4."""
    ids = -np.ones((n, n), dtype=np.int64)
    first = np.zeros((n, n, 2), dtype=np.int64)
    flat = np.zeros((n, n), dtype=bool)
    count = 0
    for t in range(-2 * n, 2 * n):
        for s in range(-2 * n, 2 * n):
            ax, ay = t + 2 * s, t - 2 * s
            if not (0 <= ax < n and 0 <= ay < n):
                continue
            for along_x, cells in ((True, ((0, 0), (1, 0))), (False, ((0, 1), (0, 2)))):
                for cx, cy in cells:
                    gx, gy = (ax + cx) % n, (ay + cy) % n
                    ids[gy, gx] = count
                    first[gy, gx] = (ax % n, (ay + (0 if along_x else 1)) % n)
                    flat[gy, gx] = along_x
                count += 1
    assert (ids >= 0).all()
    return ids, first, flat


def pavement(detail):
    """Herringbone pavers 1 stud by half a stud with their joint."""
    cell = PX * 0.5
    n = int(round(WORK / cell))
    ids_c, first_c, flat_c = herringbone_cells(n)
    y, x = np.mgrid[0:WORK, 0:WORK].astype(np.float64)
    cx, cy = (x // cell).astype(np.int64), (y // cell).astype(np.int64)
    ids = ids_c[cy, cx]
    fx, fy = first_c[cy, cx, 0], first_c[cy, cx, 1]
    flat = flat_c[cy, cx]
    lx = (x - fx * cell) % WORK
    ly = (y - fy * cell) % WORK
    w = np.where(flat, 2 * cell, cell)
    h = np.where(flat, cell, 2 * cell)
    edge = np.minimum(np.minimum(lx, w - lx), np.minimum(ly, h - ly))
    edge = edge + noise(WORK, PX * 0.1, 13) * 0.4
    joint = PX * 0.06
    face = bevel(edge, joint, PX * 0.05)
    grain = surface(detail, ids, lx, ly, 14)
    tones = element_tones(int(ids.max()) + 1, 15, 0.03, 0.1, [0.9, 0.9, 0.92])
    paver = np.array([0.52, 0.53, 0.50]) * tones[ids] * (1.0 + 0.08 * grain[..., None])
    paver *= (1.0 + 0.02 * noise(WORK, PX * 1.2, 16))[..., None]
    gap = np.array([0.18, 0.2, 0.18])
    colour = gap + (paver - gap) * face[..., None]
    height = 0.2 + 0.8 * face + 0.04 * grain * face
    return colour, height


def mossypavement(detail, moss):
    """The pavers with moss grown over them, thin enough to show their joints through it."""
    colour, height = pavement(detail)
    shown = 0.3 + 0.14 * np.clip(noise(WORK, PX * 0.9, 31), -1.5, 1.5)
    moss = moss / moss.mean(axis=(0, 1)) * np.array([0.52, 0.51, 0.24])
    colour = moss + (colour * np.array([0.95, 1.0, 0.8]) - moss) * shown[..., None]
    return colour, height


def woodplanks(detail):
    """Planks running along X, 1 stud wide and 8 long, each row starting at a place of its own,
    with thin pale joints."""
    rows = 16
    bh = WORK / rows
    rng = np.random.default_rng(21)
    y, x = np.mgrid[0:WORK, 0:WORK].astype(np.float64)
    row = np.floor(y / bh).astype(np.int64)
    ly = y - row * bh
    ids = np.zeros((WORK, WORK), dtype=np.int64)
    lx = np.zeros((WORK, WORK))
    ends = np.zeros((WORK, WORK))
    count = 0
    for r in range(rows):
        # Cuts round the row that wrap.
        lengths = np.full(2, WORK / 2)
        start = rng.uniform(0, WORK)
        cuts = (start + np.concatenate([[0.0], np.cumsum(lengths)[:-1]])) % WORK
        order = np.argsort(cuts)
        cuts = cuts[order]
        lens = lengths[order]
        xs = x[row == r]
        pos = (xs - cuts[0]) % WORK
        rel = (cuts - cuts[0]) % WORK
        k = np.searchsorted(rel, pos, side="right") - 1
        local = pos - rel[k]
        ids[row == r] = count + k
        lx[row == r] = local
        ends[row == r] = np.minimum(local, lens[k] - local)
        count += len(cuts)
    edge = np.minimum(np.minimum(ly, bh - ly), ends)
    joint = PX * 0.03
    face = bevel(edge, joint, PX * 0.04)
    grain = surface(detail, ids, lx, ly, 22)
    tones = element_tones(count, 23, 0.04, 0.3, [0.88, 0.88, 0.89])
    wood = np.array([0.67, 0.58, 0.42]) * tones[ids] * (1.0 + 0.09 * grain[..., None])
    wood *= (1.0 + 0.04 * noise(WORK, PX * 0.5, 24))[..., None]
    gap = np.array([0.70, 0.64, 0.54])
    colour = gap + (wood - gap) * face[..., None]
    height = 0.2 + 0.8 * face + 0.05 * grain * face
    return colour, height


PATTERNS = {"brick": brick, "pavement": pavement, "mossypavement": mossypavement,
            "woodplanks": woodplanks}


def shape_colour(srgb, name, m):
    """Sets the colour image's mean, saturation, contrast and widest patches, as notes say."""
    px_per_stud = srgb.shape[0] / STUDS
    lin = to_linear(srgb) + 1e-3
    logs = np.log(lin / lin.mean(axis=(0, 1)))
    if m["flatten"] > 0:
        logs -= m["flatten"] * blur(logs, m["flatten_size"] * px_per_stud / 2.0)
    bright = logs @ LUMA
    logs = bright[..., None] + m["saturation"] * (logs - bright[..., None])
    if m.get("mean") is not None:
        target = to_linear(hexcolour(m["mean"]))
    else:
        own = to_linear(hexcolour(COLOURS[name]))
        level = own @ LUMA
        target = (level + m["tone"] * (own - level)) * m["bright"]

    def make(gain):
        lin_out = target * np.exp(gain * logs)
        lin_out *= target / lin_out.mean(axis=(0, 1))
        # Roll the light end off softly.
        knee = 0.82
        over = np.maximum(lin_out - knee, 0.0)
        lin_out = np.minimum(lin_out, knee) + (1.0 - knee) * np.tanh(over / (1.0 - knee))
        return to_srgb(lin_out)

    if m["contrast"] is None:
        out = make(m["gain"])
        if m["glow"] > 0:
            # Glowing cracks: how much redder than green a pixel of the generated image is,
            # spread a little and laid over in the material's default colour.
            hot = np.clip(srgb[..., 0] - srgb[..., 1] - 0.05, 0.0, 1.0)
            halo = np.clip(m["glow"] * blur(hot, m["glow_size"] * px_per_stud), 0.0, 1.0)
            out = out + (hexcolour(COLOURS[name]) - out) * halo[..., None]
        return out
    lo, hi = 0.0, 4.0
    for _ in range(30):
        mid = (lo + hi) / 2
        if (make(mid) @ LUMA).std() * 255.0 < m["contrast"]:
            lo = mid
        else:
            hi = mid
    return make((lo + hi) / 2)


def save_colour(srgb, path):
    """Saves the colour, softening its finest speckle only as much as it takes to fit LIMIT."""
    sigma = 0.0
    while True:
        soft = blur(srgb, sigma) if sigma > 0 else srgb
        image = Image.fromarray(np.clip(soft * 255 + 0.5, 0, 255).astype(np.uint8))
        image.save(path, optimize=True)
        if path.stat().st_size <= LIMIT or sigma >= 0.8:
            return
        sigma += 0.1


def normal_map(height, relief):
    """Unit normals from a height from 0 to 1 spanning `relief` studs, OpenGL convention."""
    per_pixel = STUDS / height.shape[0]
    h = height * relief
    dx = (np.roll(h, -1, axis=1) - np.roll(h, 1, axis=1)) / (2 * per_pixel)
    # Rows run down the image; Y points up it.
    dy = (np.roll(h, 1, axis=0) - np.roll(h, -1, axis=0)) / (2 * per_pixel)
    n = np.stack([-dx, -dy, np.ones_like(h)], axis=-1)
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


def make(name, folder, target):
    """Makes one material's three images."""
    m = dict(BASE, **MATERIALS[name])
    if name.endswith("-side"):
        target = target / "sides"
        target.mkdir(exist_ok=True)
        name = name.removesuffix("-side")
    if "pattern" in m:
        surfaces = [tile(load(folder, m[k])) for k in ("detail", "moss") if k in m]
        colour, height = PATTERNS[m["pattern"]](*surfaces)
    else:
        colour = tile(load(folder, m["source"], m["crop"]))
        if m["repeat"] > 1:
            # Features too large for their size in studs: the tile holds the image n times.
            part = WORK // m["repeat"]
            small = Image.fromarray((np.clip(colour, 0, 1) * 255 + 0.5).astype(np.uint8))
            small = np.asarray(small.resize((part, part), Image.LANCZOS), dtype=np.float64) / 255.0
            colour = np.tile(small, (m["repeat"], m["repeat"], 1))
        height = None
    colour = np.clip(colour, 0.0, 1.0)
    small = np.asarray(
        Image.fromarray((colour * 255 + 0.5).astype(np.uint8)).resize((SIZE, SIZE), Image.LANCZOS),
        dtype=np.float64,
    ) / 255.0
    shaped = shape_colour(small, name, m)
    save_colour(shaped, target / f"{name}.png")

    lum = shaped @ LUMA
    lum = (lum - lum.mean()) / (lum.std() + 1e-9)
    if height is None:
        h = lum
    else:
        h = Image.fromarray(height.astype(np.float32)).resize((SIZE, SIZE), Image.LANCZOS)
        h = np.asarray(h, dtype=np.float64)
        h = (h - h.mean()) / (h.std() + 1e-9) + 0.25 * lum
    # Take out the widest patches, and the finest speckle that would only shimmer.
    h = h - blur(h, SIZE / STUDS * 1.5)
    h = blur(h, 0.7)
    h = (h - h.min()) / (h.max() - h.min() + 1e-9)
    n = normal_map(h, m["relief"])
    # Kept at half the colour's size: averaged over each 2 by 2 and made unit again.
    n = n.reshape(MAP, 2, MAP, 2, 3).mean(axis=(1, 3))
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    Image.fromarray(((n * 0.5 + 0.5) * 255 + 0.5).astype(np.uint8)).save(
        target / f"{name}-normal.png", optimize=True)
    rough = np.clip(m["rough"] - m["rough_by"] * (h - h.mean()) * 2.0, 0.02, 1.0)
    rough = rough.reshape(MAP, 2, MAP, 2).mean(axis=(1, 3))
    Image.fromarray((rough * 255 + 0.5).astype(np.uint8), mode="L").save(
        target / f"{name}-roughness.png", optimize=True)


def main():
    folder, target = Path(sys.argv[1]), Path(sys.argv[2])
    names = sys.argv[3:] or list(MATERIALS)
    target.mkdir(parents=True, exist_ok=True)
    for name in names:
        make(name, folder, target)
        print(name)


if __name__ == "__main__":
    main()
