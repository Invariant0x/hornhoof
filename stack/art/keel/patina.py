"""Build patina.png with NumPy (Blender's bundled Python works).

Tile size is 1.1 m. RG stores OpenGL tangent normal XY, B roughness, A wear.
PNG rows go down, texture V goes up. Load as linear data, flipY, straight alpha.
"""

from pathlib import Path
from struct import pack
from zlib import compress, crc32

import numpy as np

OUT = Path(__file__).resolve().parents[3] / "src/slices/directions/ship/flight/ui/web/assets/models/patina.png"
N = 1536
rng = np.random.default_rng(27041)


def smooth(lo, hi, x):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


def field(nx, ny=None):
    """Interpolated random lattice on a torus, with no duplicated end samples."""
    ny = ny or nx
    values = rng.standard_normal((ny, nx), dtype=np.float32)
    for axis, count in ((1, nx), (0, ny)):
        u = np.arange(N, dtype=np.float32) * (count / N)
        k = u.astype(np.int32)
        t = smooth(0, 1, u - k).reshape((1, N) if axis else (N, 1))
        a = values.take(k, axis=axis)
        b = values.take((k + 1) % count, axis=axis)
        values = a + (b - a) * t
    return (values - values.mean()) / values.std()


def scoring(grain):
    """Tapered gouges, often in small parallel groups, with raised burrs."""
    cut = np.zeros_like(grain)
    burr = np.zeros_like(grain)
    for _ in range(31):
        x, y = rng.integers(N, size=2)
        angle = rng.choice([0, 0, 0, 0.58, -0.7, np.pi / 2]) + rng.normal(0, 0.14)
        for _ in range(rng.integers(1, 5)):
            a = angle + rng.normal(0, 0.025)
            c, s = np.cos(a), np.sin(a)
            length = min(105, 6 + rng.exponential(24))  # half length, in texels
            radius = rng.uniform(0.55, 1.28)
            dx, dy = (np.ceil(np.abs([c, s]) * length + 12)).astype(int)
            iy, ix = np.ogrid[-dy : dy + 1, -dx : dx + 1]
            tile = ((iy + y) % N, (ix + x) % N)
            u = (ix * c + iy * s) / length
            v = iy * c - ix * s + 0.15 * grain[tile] + rng.normal(0, 0.55) * u**2
            taper = 1 - smooth(0.24, 1, np.abs(u))
            d = np.abs(v) / (0.36 + radius * taper)
            strength = taper * rng.uniform(0.52, 1.0)
            cut[tile] = np.maximum(cut[tile], strength * (1 - smooth(0.15, 1.15, d)))
            ridge = 1 - smooth(0, 0.74, np.abs(d - 1.31))
            burr[tile] = np.maximum(burr[tile], strength * ridge)
            x, y = [x, y] + rng.integers(-16, 17, size=2)
    return cut, burr


def rolled_layer(low, high, axial_sigma):
    # The stock is ground along its long axis. Limiting energy by physical
    # frequency keeps the fine feed marks distinct at close range and quiet
    # in the mip levels. All distances are in metres.
    fu = np.fft.rfftfreq(N, 1.10 / N)[None, :]
    fv = np.fft.fftfreq(N, 1.10 / N)[:, None]
    taper = np.exp(-0.5 * (fu / axial_sigma) ** 2)
    band = smooth(low * 0.68, low, abs(fv)) * (1 - smooth(high * 0.82, high, abs(fv)))
    spectrum = np.fft.rfft2(rng.standard_normal((N, N), dtype=np.float32))
    layer = np.fft.irfft2(spectrum * taper * band)
    return (layer / layer.std()).astype("f")


def patina():
    # Satin rolling marks. The quiet field only perturbs the finish, never
    # forces a patch of the base colour to become exposed white metal.
    grain = field(314)
    feed = rolled_layer(47, 153, 2.6)
    fine = rolled_layer(150, 442, 7.2)
    brush = 0.61 * feed + 0.39 * fine
    sand = rng.standard_normal((N, N), dtype=np.float32)
    cuts, burrs = scoring(grain)
    height = 0.034 * grain + 0.128 * brush + 0.019 * sand - 0.26 * cuts + 0.079 * burrs
    x = (np.roll(height, 1, 1) - np.roll(height, -1, 1)) * 0.5
    y = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) * 0.5
    scale = 0.5 / np.sqrt(1 + x * x + y * y)
    rough = 0.59 + 0.032 * grain + 0.046 * brush - 0.14 * cuts - 0.097 * burrs
    wear = 0.5 + 0.037 * brush + 0.022 * sand + 0.028 * grain + 0.143 * burrs - 0.198 * cuts
    packed = np.stack((0.5 + x * scale, 0.5 + y * scale, np.clip(rough, 0.16, 0.97), wear), -1)
    return np.rint(packed * 255).astype(np.uint8)


def png(data):
    # Direct bytes bypass display transforms, alpha conversion and gamma tags.
    def chunk(tag, payload):
        return pack(">I", len(payload)) + tag + payload + pack(">I", crc32(tag + payload))

    rgb = data.astype(np.int16)
    left = np.pad(rgb[:, :-1], ((0, 0), (1, 0), (0, 0)))
    up = np.pad(rgb[:-1], ((1, 0), (0, 0), (0, 0)))
    residual = (rgb - ((left + up) // 2)).astype(np.uint8)
    rows = b"".join(b"\x03" + row.tobytes() for row in residual)
    header = pack(">IIBBBBB", data.shape[1], data.shape[0], 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", compress(rows, 7))
        + chunk(b"IEND", b"")
    )


if __name__ == "__main__":
    OUT.write_bytes(png(patina()))
