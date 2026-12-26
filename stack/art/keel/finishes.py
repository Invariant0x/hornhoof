"""Tiling, linear material data for close inspection of individual game meshes.

R = walnut density, G = cotton twill, B = tanned hide, A = satin/tool marks.
The relief is evaluated in the unrotated component's own metre coordinates.
"""

import numpy as np
import patina
from patina import OUT, png, field, rng, scoring

patina.N = N = 1024

yy, xx = np.meshgrid(np.arange(N, dtype="f") / N, np.arange(N, dtype="f") / N, indexing="ij")
tau = 2 * np.pi


def wood():
    # Bend continuous annual rings around a few small knots. Periodic distance
    # keeps the tiny fibres and the larger growth bands seamless across edges.
    p = yy + 0.008 * field(2, 4) + 0.003 * field(4, 13) + 0.00084 * field(8, 42)
    heart = np.zeros((N, N), dtype="f")
    for u, v, r in [(0.17, 0.73, 0.036), (0.63, 0.32, 0.051), (0.45, 0.98, 0.019), (0.852, 0.548, 0.024)]:
        x, y = (xx - u + 0.5) % 1 - 0.5, (yy - v + 0.5) % 1 - 0.5
        d = ((x / 1.69) ** 2 + y**2) ** 0.5 / r
        p -= y * np.exp(-d * d * 1.38) * 0.84
        heart += (0.49 + 0.37 * np.cos(15 * d)) * np.exp(-d * d * 7.0)
    ring = np.cos(49 * tau * p)
    grain = 0.064 * field(12, 241) + 0.032 * field(33, 488) + 0.029 * field(4, 41)
    early = 0.077 * ring - 0.18 * (0.5 - 0.5 * ring) ** 8 + 0.053 * np.sin(105 * tau * p)
    pores = np.maximum(0, field(75, 347) - 1.58) ** 1.15
    return 0.53 + grain + early - 0.15 * pores - heart


def twill():
    # A two-over, two-under twill, with slight variations between yarns.
    s = xx * 112 + 0.081 * field(18)
    t = yy * 120 + 0.079 * field(18)
    warp, weft = np.sin(np.pi * s) ** 2, np.sin(np.pi * t) ** 2
    skips = 0.5 + 0.5 * np.sin((s + t) * np.pi * 0.5)
    weave = (warp - 0.5) * skips + (weft - 0.5) * (1 - skips)
    return 0.5 + 0.48 * weave + 0.053 * field(18, 110) + 0.038 * field(106, 22) + 0.024 * field(317)


def hide():
    # A periodic network of shallow creases, with soft leather grain in between.
    tiles = 84
    seeds = rng.uniform(0.07, 0.93, (tiles, tiles, 2)).astype("f")
    x = xx * tiles + 0.2 * field(13)
    y = yy * tiles + 0.2 * field(13)
    i, j = np.floor(x).astype(int), np.floor(y).astype(int)
    a, b = np.full_like(xx, 10), np.full_like(xx, 10)
    for u in (-1, 0, 1):
        for v in (-1, 0, 1):
            loc = seeds[(j + v) % tiles, (i + u) % tiles]
            d = ((loc[:, :, 0] + i + u - x) ** 2 + (loc[:, :, 1] + j + v - y) ** 2) ** 0.5
            b = np.minimum(b, np.maximum(a, d))
            a = np.minimum(a, d)
    ridge = np.exp(-7.7 * (b - a))
    return 0.57 - 0.25 * ridge + 0.067 * field(64) + 0.032 * field(385)


def satin():
    grain = field(174)
    valleys, edges = scoring(grain)
    return (
        0.51 + 0.073 * field(4, 421) + 0.037 * field(22, 589) + 0.022 * grain - 0.32 * valleys + 0.151 * edges
    )


if __name__ == "__main__":
    channels = np.stack((wood(), twill(), hide(), satin()), axis=2)
    data = np.rint(255 * np.clip(channels, 0.015, 0.99)).astype(np.uint8)
    OUT.with_name("finishes.png").write_bytes(png(data))
