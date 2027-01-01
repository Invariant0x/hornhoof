"""The four dry docking interfaces share one seal, throat, shutter and clamp pattern."""

from math import cos, sin, tau
from terminal_parts import BOTH, X, block, face, fasten, front

FACE = -7.40
AXIS = 1.14
FREIGHT = ((-18.718, -1.391), (-13.971, -1.391), (-9.534, -1.391))
BORE = 1.05
FLANGE = 1.34


def strip(k, x, y, z, width, height, depth):
    """Join the clipped ends of a lamp at one vertex, retaining its full span."""
    r, h = min(width, height) / 2, max(width, height) / 2
    points = [(-r, r - h), (0, -h), (r, r - h), (r, h - r), (0, h), (-r, h - r)]
    if width > height:
        points = [(v, -u) for u, v in points]
    front(k, x, [(y + u, z + v) for u, v in points], depth, "room")


def shutter(k, y, z, detailed):
    """Continuous backing plate under the two stiffeners and the centre joint."""
    segments = 48 if detailed else 32
    k.cyl((FACE - 1.062, y, z), 1.12, 0.113, "void", X, segments)
    k.cyl((FACE - 0.995, y, z), 1.0, 0.099, "iron", X, segments)
    for s in BOTH:
        face(k, FACE - 0.917, y + s * 0.284, z, 0.381, 1.52, 0.109, "cold", 0.116, 0.014 if detailed else 0)
        face(k, FACE - 0.887, y + s * 0.18, z, 0.053, 0.571, 0.061, "grout", 0.017)
        strip(k, FACE - 0.867, y + s * 0.714, z, 0.023, 0.225, 0.141)
    face(k, FACE - 0.877, y, z, 0.029, 1.965, 0.065, "void")
    strip(k, FACE - 0.856, y, z + 0.827, 0.447, 0.027, 0.145)
    if detailed:
        block(k, FACE - 0.752, y, z - 1.09, 1.06, 0.527, 0.073, "iron", 0.025)


def clamps(k, y, z, detailed):
    """Eight captive dogs. None projects onto the machined sealing land."""
    for i in range(24):
        t = tau * i / 24
        a, b = cos(t), sin(t)
        if i % 3 == 0:
            for offset, size, mat, bevel in (
                (0.629, (0.756, 0.266, 0.298), "iron", 0.025),
                (0.254, (0.072, 0.221, 0.247), "rib", 0.014),
                (0.213, (0.025, 0.029, 0.088), "room", 0),
            ):
                k.box(
                    (FACE - offset, y + a * 1.566, z + b * 1.566),
                    size,
                    mat,
                    bevel=bevel if detailed else 0,
                    rot=(t, 0, 0),
                    segments=1,
                )
        elif detailed:
            k.box((FACE - 0.832, y + a * 1.668, z + b * 1.668), (0.522, 0.126, 0.093), "sheet", rot=(t, 0, 0))
        if detailed:
            fasten(k, FACE - 0.741, y + a * 1.637, z + b * 1.637, 0.046)


def interface(k, y=0.0, z=AXIS):
    # The seal is identical on every port. Only the rear, unseen tooling
    # and the bevel tessellation differ at the distant freight berths.
    center = (FACE, y, z)
    detailed = y == 0.0
    # The front return is inside the solid sealing land. Terminate both
    # edges within it and keep its full 96-sided mating profile.
    k.lathe(
        center,
        X,
        [(-0.102, 1.064), (-1.331, 1.064), (-1.331, 1.706), (-0.799, 1.69), (-0.591, 1.469), (-0.102, 1.323)],
        "carbon",
        n=64 if detailed else 28,
    )
    k.lathe(
        center,
        X,
        [(-0.184, 1.303), (-0.111, FLANGE), (0, FLANGE), (0, BORE), (-0.184, BORE)],
        "rib",
        n=96,
        closed=True,
    )
    k.lathe(
        center,
        X,
        [(-0.33, 1.351), (-0.33, 1.394), (-0.271, 1.432), (-0.223, 1.391), (-0.224, 1.335)],
        "ochre",
        n=64 if detailed else 32,
    )
    shutter(k, y, z, detailed)
    clamps(k, y, z, detailed)
