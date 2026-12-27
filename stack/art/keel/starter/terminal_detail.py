"""Thin service metalwork of the dock. Attachments follow the bearing,
carriage, risers and clearance planes of the three structural sections.
"""

from math import sin, cos, tau

from terminal_parts import BOTH, X, Y, Z, block, face, fasten, member
from shell_parts import loft


def sector(k, center, low, high, profile, mat, steps):
    """A partial annular extrusion with a closed end plate at each joint."""
    rows = []
    for i in range(steps + 1):
        t = low + (high - low) * i / steps
        rows.append([(center[0] + r * cos(t), center[1] + r * sin(t), z) for r, z in profile])
    loft(k, rows, mat)


def collector(k):
    """Segmented thermal screen and its tensioned supports over the elevator."""
    origin = (-15.791, 4.942)

    def radial(t, r, h):
        return origin[0] + r * cos(t), origin[1] + r * sin(t), h

    # The gap ahead of the screen exposes the inspection ladder and slip rings.
    for j, (a, b) in enumerate(((-2.34, -1.24), (-1.212, -0.414), (-0.389, 0.475), (0.544, 1.442))):
        radius = 3.937 if j < 2 else 3.664
        sector(
            k,
            origin,
            a,
            b,
            [
                (2.44, 8.31),
                (2.441, 8.554),
                (radius - 0.107, 8.952),
                (radius, 8.875),
                (radius - 0.023, 8.732),
                (3.117, 8.501),
            ],
            "cold" if j != 1 else "iron",
            12,
        )
        sector(
            k,
            origin,
            a + 0.01,
            b - 0.01,
            [
                (radius - 0.094, 8.756),
                (radius - 0.09, 8.806),
                (radius + 0.041, 8.807),
                (radius + 0.036, 8.759),
            ],
            "rib",
            12,
        )
        for i in range(5):
            t = a + 0.031 + (b - a - 0.062) * i / 4
            member(k, radial(t, 2.749, 7.801), radial(t, radius - 0.096, 8.727), 0.067, "sheet")
            if i == 2:
                member(k, radial(t, 1.41, 9.297), radial(t, radius - 0.14, 8.933), 0.044, "rib")
            if i in (0, 4):
                k.cyl(radial(t, radius - 0.064, 8.937), 0.055, 0.081, "ice" if j == 2 else "oil", Z, 8)
    for i in range(12):
        t = tau * i / 12
        p = radial(t, 2.401, 6.422)
        k.box(p, (0.186, 0.36, 0.676), "cold" if i % 3 else "iron", rot=(0, 0, t))
        if i % 2 == 0:
            k.cyl(radial(t, 2.583, 6.41), 0.061, 0.998, "rib", Z, 8)
    # A pair of approach antennas with support stays, off the drum centre.
    for t, h in ((-1.25, 11.771), (0.18, 10.624)):
        base = radial(t, 1.074, 9.458)
        head = radial(t, 1.593, h)
        k.rod(base, head, 0.029, "bright", n=6)
        for side in BOTH:
            k.rod(radial(t + 0.437 * side, 1.32, 9.421), head, 0.011, "iron", n=5)
        k.cyl(head, 0.034, 0.081, "room", Z, 8)


def supply_run(k, x, y0, y1, z):
    """Two pipe runs terminate in the manifold. A shallow offset clears the guides."""
    for i, (d, r, mat) in enumerate(((0, 0.037, "oil"), (0.094, 0.026, "rib"))):
        v = z + d
        points = [
            (x - 0.382, y0, v - 0.319),
            (x - 0.073, y0, v - 0.319),
            (x, y0 + 0.095, v - 0.274),
            (x, y0 + 0.241, v - 0.064),
            (x, y0 + 0.344, v),
            (x, y1 - 0.378, v),
            (x, y1 - 0.238, v - 0.023),
            (x, y1 - 0.126, v - 0.116),
            (x, y1, v - 0.151),
            (x - 0.453, y1, v - 0.151),
        ]
        k.pipe(points, r, mat, n=7)
        for y in (y0 + 0.48, y1 - 0.433):
            k.cyl((x, y, v), r + 0.014, 0.122, "rust" if i == 1 else "bright", Y, 8)
    for y in (y0 + 0.631, (y0 + y1) / 2, y1 - 0.541):
        face(k, x + 0.055, y, z + 0.033, 0.063, 0.232, 0.419, "iron")
        face(k, x + 0.07, y, z + 0.033, 0.085, 0.109, 0.054, "rib")


def roller_guides(k):
    """Limit switches, pulley guards and twin feeds inside the lift well."""
    y = -6.754
    for side in BOTH:
        u = y + side * 0.932
        k.cyl((-8.119, u, -1.416), 0.025, 9.471, "rib", Z, 8)
        for z in (-5.571, -4.458, -2.025, -1.704, -0.275, 0.565, 1.404, 2.322):
            face(k, -7.809, u, z, 0.216, 0.091, 0.57, "cold", 0.012)
        for z in (2.664, -6.083):
            k.cyl((-7.953, y + side * 0.57, z), 0.219, 0.221, "carbon", X, 14)
            k.cyl((-7.834, y + side * 0.57, z), 0.156, 0.039, "iron", X, 12)
            k.cyl((-7.801, y + side * 0.57, z), 0.064, 0.054, "oil", X, 8)
    for side in BOTH:
        u = y + side * 0.241
        k.cyl((-8.18, u, 0.89), 0.018, 3.472, "oil", Z, 6)
    face(k, -7.737, y, 2.941, 1.71, 0.112, 0.798, "carbon", 0.029)
    face(k, -7.723, y, 2.928, 0.469, 0.031, 0.067, "ice")
    for i in range(6):
        block(k, -7.813, y + (i - 2.5) * 0.296, -0.876, 0.226, 0.268, 0.091, "rib" if i in (0, 5) else "iron")


def gate_trim(k):
    p = (-7.40, 0, 1.14)
    k.lathe(
        p, X, [(-0.181, 1.369), (-0.126, 1.373), (-0.126, 1.317), (-0.181, 1.307)], "oil", n=48, closed=True
    )
    # The machined sealing face is entirely clear for the moving nose.
    for i in range(16):
        t = (i + 0.5) * tau / 16
        a, b = cos(t), sin(t)
        k.box((-7.839, a * 1.43, 1.14 + b * 1.43), (0.223, 0.102, 0.143), "grout", rot=(t, 0, 0))
        k.cyl((-7.713, a * 1.431, 1.14 + b * 1.431), 0.033, 0.069, "rib", X, 6)
    # Secondary return pipes and the lead-in guides at both sides of the throat.
    for side in BOTH:
        for i, mat in enumerate(("iron", "oil")):
            u = side * (1.809 + 0.094 * i)
            k.pipe(
                [
                    (-8.611, u, -0.683),
                    (-8.297, u, -0.614),
                    (-8.172, u, -0.496),
                    (-8.094, u, -0.237),
                    (-8.094, u, 2.524),
                    (-8.11, u, 2.685),
                    (-8.229, u + 0.185 * side, 2.881),
                    (-8.512, u + 0.321 * side, 2.936),
                ],
                0.036,
                mat,
                n=7,
            )
        for z in (0.293, 1.058, 2.058):
            face(k, -8.035, side * 1.884, z, 0.212, 0.092, 0.686, "sheet", 0.023)
    for v in (-0.611, 0.974, 2.511):
        u = -5.385
        face(k, -7.641, u, v, 0.311, 0.113, 0.491, "iron", 0.017)
        fasten(k, -7.636, u, v, 0.032)


def roof_skin(k):
    """Overlapping heat shields, recessed locking strips, service covers."""
    for i in range(6):
        y = -5.47 + 1.68 * i
        x = -10.019
        block(k, x + 0.053, y, 6.462, 1.798, 1.553, 0.033, "grout", 0.079)
        for j, (offset, width) in enumerate(((-0.528, 0.527), (0.363, 1.201))):
            block(k, x + offset, y, 6.483, width, 1.504, 0.04, "cold" if (i + j) % 3 else "iron", 0.079)
            if i in (1, 4) and j:
                block(k, x + offset, y, 6.51, 0.785, 0.991, 0.029, "carbon", 0.072)
                for h in range(6):
                    block(k, x + offset, y + (h - 2.5) * 0.14, 6.53, 0.679, 0.066, 0.025, "sheet")
            for s in BOTH:
                block(k, x + offset, y + 0.641 * s, 6.501, width * 0.412, 0.046, 0.021, "oil")
        face(k, -8.922, y, 6.238, 1.541, 0.096, 0.129, "carbon")
        face(k, -8.909, y - 0.291, 6.251, 0.691, 0.019, 0.086, "rib")
    for y in (-5.721, -4.206, -1.525, 1.136, 2.884):
        member(k, (-9.744, y, 4.486), (-9.561, y, 5.738), 0.056, "rib")
        member(k, (-9.837, y, 5.727), (-9.147, y, 6.117), 0.061, "sheet")


def concourse(k):
    gate_trim(k)
    roller_guides(k)
    roof_skin(k)
    supply_run(k, -8.341, -5.174, -1.862, 3.071)
    supply_run(k, -8.341, -1.529, 2.018, 3.113)


def freight_services(k):
    for y in (-13.917, -9.319):
        supply_run(k, -7.964, y - 1.988, y + 1.861, 0.609)
        for side in BOTH:
            face(k, -7.592, y + side * 1.528, -1.505, 0.065, 2.077, 0.492, "oil")
            for z in (-2.315, -1.816, -0.582):
                face(k, -7.564, y + side * 1.528, z, 0.14, 0.078, 0.241, "carbon", 0.012)
