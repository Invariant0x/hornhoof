"""Shipyard fabrications shared by the fixed sections of orbital berth 01.

Station coordinates are the tug's Blender metres, with +X out of the lock.
The repetition is structural: a lift bay is 3.6 m wide, a storey 3.2 m high.
"""

from math import pi
from mathutils import Vector

from shell_parts import loft

X = (1, 0, 0)
Y = (0, 1, 0)
Z = (0, 0, 1)
BOTH = (-1, 1)

# The non-luminous colours are swatches of the same rolled stock. The
# exporter packs them into one vertex-colour material across all three bays.
STOCK = {
    "void": "090F13",
    "grout": "171F24",
    "carbon": "242B2D",
    "cold": "303B42",
    "iron": "363E40",
    "sheet": "464E50",
    "rib": "596568",
    "bright": "899491",
    "rust": "564438",
    "ochre": "786041",
    "chalk": "ADA895",
    "tint": "1D3036",
    "grease": "212725",
    "oil": "4D5854",
    "seal": "35322B",
}
POLISHED = {"rib", "bright", "rust", "tint", "oil"}
LUMINAIRE = {
    "room": ("F6AC62", 1.10),
    "ice": ("A8D9E8", 1.67),
}


def install(k):
    for name, color in STOCK.items():
        metal, roughness = (0.83, 0.31) if name in POLISHED else (0.57, 0.54)
        k.finish(name, color, metal=metal, rough=roughness)
    for name, (color, power) in LUMINAIRE.items():
        k.finish(name, color, metal=0.03, rough=0.37, glow=power)
    k.finish("portGlass", "526569", metal=0.16, rough=0.16, kind="glass")


def block(k, x, y, z, length, width, height, mat="iron", cut=0, radius=0):
    k.box((x, y, z), (length, width, height), mat, bevel=radius, cut=cut, segments=1)


def face(k, x, y, z, width, height, depth, mat, cut=0, radius=0):
    """Face plate orthogonal to the approach axis. x specifies its outer face."""
    k.box(
        (x - depth / 2, y, z),
        (width, height, depth),
        mat,
        bevel=radius,
        cut=cut,
        rot=(pi / 2, 0, pi / 2),
        segments=1,
    )


def front(k, x, points, depth, mat, bevel=0):
    loft(k, [[(d, y, z) for y, z in points] for d in (x - depth, x)], mat, bevel)


def member(k, a, b, width, mat="iron", depth=None):
    p, q = Vector(a), Vector(b)
    axis = q - p
    k.box(
        (p + q) / 2, (width, depth or width, axis.length), mat, rot=axis.to_track_quat("Z", "Y").to_matrix()
    )


def fasten(k, x, y, z, r=0.072):
    k.cyl((x + 0.004, y, z), r, 0.06, "grout", axis=X, n=8)
    k.cyl((x + 0.039, y, z), r * 0.69, 0.038, "bright", axis=X, n=6, r2=r * 0.61)


def bulkhead(k, x, y, z, width, height, mat="iron", cut=0.17, bolts=False):
    face(k, x - 0.064, y, z, width, height, 0.184, "grout", cut)
    face(k, x, y, z, width - 0.078, height - 0.078, 0.101, mat, cut, 0.018)
    if bolts:
        for s in BOTH:
            for t in BOTH:
                fasten(k, x, y + s * (width / 2 - 0.157), z + t * (height / 2 - 0.169), 0.053)


def window(k, x, y, z, width, height, serial):
    """A flight controller's compartment set behind the pressure skin."""
    # Partial blinds, equipment and ceiling reflectors interrupt the light.
    active = serial in (1, 3, 6, 9, 11)
    face(k, x + 0.016, y, z, width, height, 0.038, "tint" if active else "grout")
    if active:
        lamp = "ice" if serial in (3, 11) else "room"
        side = 1 if serial % 3 else -1
        face(k, x + 0.024, y + side * width * 0.11, z + 0.052, width * 0.57, 0.054, 0.016, lamp)
        face(k, x + 0.051, y - side * 0.13, z - 0.025, 0.064, height * 0.58, 0.041, "iron")
        face(k, x + 0.076, y + side * 0.053, z - height * 0.31, width * 0.543, height * 0.26, 0.072, "carbon")
        if serial != 6:
            face(k, x + 0.082, y + side * 0.086, z - height * 0.247, width * 0.26, 0.021, 0.018, lamp)
    elif serial in (2, 8):
        face(k, x + 0.048, y, z - 0.02, width * 0.79, height * 0.52, 0.065, "cold")
    if k.current == "G01_Concourse":
        # One plane per pane. A single thin section of smoky glass sits in
        # front of the interior; a rear pane would double-tint the aperture.
        p = [
            (x + 0.112, y + a * (width + 0.032) / 2, z + b * (height + 0.018) / 2)
            for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))
        ]
        k.mesh(p, [(0, 1, 2, 3)], "portGlass")


def gallery(k, x, y, z, width, count, seed, h=0.81):
    """Narrow, staggered pressure windows under overlapping heat shields."""
    face(k, x - 0.03, y, z, width, h + 0.264, 0.324, "cold", 0.086, 0.013)
    face(k, x, y, z, width - 0.087, h + 0.092, 0.127, "void", 0.061)
    pitch = (width - 0.212) / count
    clear = min(0.262, h * 0.42)
    for i in range(count):
        a = y + (i - (count - 1) / 2) * pitch
        serial = (i * 7 + seed * 17) % 13
        skip = serial in (0, 5, 7, 10)
        if not skip:
            window(k, x, a, z, pitch - 0.049, clear, serial)
        else:
            face(k, x + 0.118, a, z, pitch - 0.018, clear + 0.06, 0.137, "iron", 0.031)
        for side in BOTH:
            v = z + side * (clear * 0.5 + (h - clear) * 0.25 + 0.024)
            face(
                k,
                x + 0.162,
                a,
                v,
                pitch - 0.013,
                (h - clear) * 0.5 + 0.038,
                0.181,
                "cold" if (i + side) % 4 else "iron",
                0.018,
            )
        if not skip:
            face(k, x + 0.144, a - pitch / 2, z, 0.028, clear + 0.027, 0.155, "sheet")
        if i % 4 == 0:
            face(k, x + 0.164, a - pitch / 2, z, 0.046, h + 0.131, 0.192, "rib")
    for side in BOTH:
        face(k, x + 0.205, y, z + side * (h / 2 + 0.031), width + 0.022, 0.057, 0.283, "sheet", 0.011)
    face(k, x + 0.211, y, z - clear * 0.5 - 0.031, width - 0.103, 0.023, 0.216, "rib")


def exchanger(k, x, y, z, width, height, count=8):
    face(k, x, y, z, width, height, 0.226, "carbon", 0.144, 0.019)
    face(k, x + 0.024, y, z, width - 0.186, height - 0.185, 0.041, "void", 0.068)
    pitch = (height - 0.233) / count
    for i in range(count):
        k.box(
            (x + 0.069, y, z + pitch * (i - (count - 1) / 2)),
            (0.18, width - 0.33, pitch * 0.39),
            "iron",
            rot=(0, -0.301, 0),
        )
    for t in BOTH:
        face(k, x + 0.17, y + t * (width / 2 - 0.133), z, 0.113, height - 0.13, 0.178, "rib", 0.024)


def girder(k, x, a, b, z, h, bays):
    """Twin truss with angular gussets, an open web and thin edge flanges."""
    for side in BOTH:
        for level in BOTH:
            block(k, x + side * 0.59, (a + b) / 2, z + level * h / 2, 0.106, b - a, 0.174, "cold")
            for lip in BOTH:
                block(
                    k,
                    x + side * 0.59,
                    (a + b) / 2,
                    z + level * h / 2 + lip * 0.082,
                    0.202,
                    b - a,
                    0.023,
                    "sheet",
                )
    step = (b - a) / bays
    for i in range(bays + 1):
        y = a + i * step
        block(k, x, y, z, 1.371, 0.096, h + 0.242, "carbon")
        for level in BOTH:
            v = z + level * h * 0.469
            face(k, x + 0.716, y, v, 0.29, 0.207, 0.074, "iron", 0.033)
            for offset in (-0.091, 0.091):
                k.cyl((x + 0.72, y + offset, v), 0.023, 0.024, "rib", axis=X, n=6)
        if i == bays:
            break
        for side in BOTH:
            rising = 1 if i % 2 == int(side > 0) else -1
            u = x + 0.593 * side
            member(k, (u, y, z - rising * h / 2), (u, y + step, z + rising * h / 2), 0.086, "iron", 0.116)
        if i % 3 == 1:
            face(k, x + 0.701, y + step / 2, z + h * 0.5, 0.338, 0.042, 0.132, "ice", 0.009)


def conduit(k, x, y0, y1, z, r, mat="rust"):
    k.cyl((x, (y0 + y1) / 2, z), r, y1 - y0, mat, Y, 12)
    count = max(2, round((y1 - y0) / 3.1))
    for i in range(count):
        u = y0 + 0.12 + i * (y1 - y0 - 0.24) / (count - 1)
        k.cyl((x, u, z), r * 1.23, 0.186, "rib", Y, 10)
        k.cyl((x, u, z), r * 1.274, 0.078, "grout", Y, 10)


def roof_vent(k, x, y, z, length, width):
    block(k, x, y, z + 0.075, length, width, 0.215, "iron", 0.18, 0.03)
    block(k, x, y, z + 0.177, length - 0.22, width - 0.25, 0.102, "void", 0.12)
    for i in range(8):
        block(
            k,
            x,
            y + (i - 3.5) * (width - 0.41) / 8,
            z + 0.248,
            length - 0.355,
            (width - 0.41) * 0.061,
            0.113,
            "sheet",
        )


def marker(k, x, y, z, colour="ice", w=0.45):
    face(k, x - 0.031, y, z, w + 0.126, 0.154, 0.337, "carbon", 0.041)
    face(k, x - 0.009, y, z, w * 0.72, 0.076, 0.098, "void", 0.021)
    face(k, x, y, z, w * 0.52, 0.029, 0.016, colour, 0.009)


def jib(k, x, y, z):
    """Gimballed twin-optic flood, with an integral light shield."""
    member(k, (x - 0.82, y, z - 0.733), (x - 0.237, y, z - 0.143), 0.089, "iron")
    block(k, x - 0.139, y, z - 0.026, 0.349, 0.477, 0.203, "grout", 0.045, 0.011)
    for i in BOTH:
        k.cyl((x + 0.029, y + i * 0.102, z), 0.073, 0.16, "iron", X, 10, r2=0.086)
        k.cyl((x + 0.114, y + i * 0.102, z), 0.059, 0.019, "void", X, 10)
        k.cyl((x + 0.124, y + i * 0.102, z), 0.032, 0.011, "ice", X, 10)
    block(k, x + 0.013, y, z + 0.096, 0.367, 0.521, 0.033, "sheet", 0.019)
