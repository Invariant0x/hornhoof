# Stations define the actual cockpit shell, from the gallery to the forward glass.
# Floor, grooved plating, roof, window frames and the sills share this outline.
PILOT_AXIS = -2.3485
PILOT_HALF = 2.2975
PILOT_PORT = PILOT_AXIS + PILOT_HALF
PILOT_STARBOARD = PILOT_AXIS - PILOT_HALF
PILOT_SILL = 0.604
PILOT_HEADER = 2.456


@contextmanager
def recessed_collar():
    # The disconnected 1–2 hatch is a flush cover inside the armour line.
    # Keep the round bore and every retaining dog on the old X/Z axes.
    # No part of the passage or the open docking frame is in this scope.
    start = {name: len(group.verts) for name, group in groups.items()}
    with close_surface(0.75):
        yield
    for name, group in groups.items():
        for i in range(start.get(name, 0), len(group.verts)):
            x, y, z = group.verts[i]
            group.verts[i] = (x, PILOT_STARBOARD - 0.12 + 0.255 * (y - PILOT_STARBOARD), z)


def pilothouse():
    global part
    centre = PILOT_AXIS
    stations = [(0.79, PILOT_HALF), (6.22, PILOT_HALF), (8.41, 1.9665), (10.15, 0.674)]

    def half(x):
        for (a, p), (b, q) in zip(stations, stations[1:]):
            if x <= b:
                return p + (q - p) * (x - a) / (b - a)
        return stations[-1][1]

    def section(a, b, low, high, margin):
        xs = [a] + [u for u, _ in stations if a < u < b] + [b]
        return [
            (u, centre + v * (half(u) - margin))
            for v, row in ((low, xs), (high, reversed(xs)))
            for u in row
        ]

    part = "Frame"
    for z, h, m, margin in [
        (-0.348, 0.672, coal, 0),
        (-0.64, 0.354, heavy, 0.135),
        (-0.794, 0.152, black, 0.285),
    ]:
        prism(section(0.79 + margin, 10.15 - margin, -1, 1, margin), z, h, m)
    boundaries = [0.96 + i * (6.22 - 0.96) / 6 for i in range(6)] + [6.22, 7.315, 8.41, 9.23, 9.975]
    for i, (a, b) in enumerate(zip(boundaries, boundaries[1:])):
        x = (a + b) / 2
        n = 4 if i < 9 else 2
        for j in range(n):
            lo, hi = 2 * j / n - 1, 2 * (j + 1) / n - 1
            prism(
                section(a + 0.006, b - 0.006, lo + 0.004, hi - 0.004, 0.18),
                0,
                0.055,
                deck if (i + j) % 3 else iron,
            )
            prism(section(a + 0.06, b - 0.06, lo + 0.036, hi - 0.036, 0.18), 0.032, 0.011, deck)
            for q in range(11):
                v = (lo + hi) / 2 + (q - 5) * (hi - lo - 0.11) / 11
                prism(section(a + 0.078, b - 0.078, v - 0.0034, v + 0.0034, 0.18), 0.039, 0.006, coal)
            if i < 9:
                for side in [-1, 1]:
                    yp = centre + hi * (half(x + side * 0.17) - 0.18) - 0.047
                    box(x + side * 0.17, yp, 0.034, 0.086, 0.043, 0.015, brass)
                    box(x + side * 0.17, yp, 0.046, 0.028, 0.013, 0.009, rubber)
        for side in (-1, 1):
            length = (half(b) - 0.24) * 0.68
            yy = centre + side * (length * 0.5 + 0.089)
            box(x, yy, -0.864, b - a - 0.055, length, 0.118, plate if i % 3 else iron, 0.021, cut=0.09)
            if length > 0.59:
                box(x, yy, -0.947, 0.51, 0.542, 0.051, coal, 0.008)
                for q in range(4):
                    box(x + 0.101 * (q - 1.5), yy, -0.985, 0.049, 0.376, 0.036, plate)
    part = "Roof"
    prism(section(0.825, 10.115, -1, 1, 0.035), 2.453, 0.166, heavy)
    for i, (a, b) in enumerate(zip(boundaries, boundaries[1:])):
        prism(section(a + 0.014, b - 0.014, -1, 1, 0.19), 2.583, 0.152, iron if i % 2 else plate)
        for side in [-1, 1]:
            for u in [a + 0.09, b - 0.09]:
                bolt(u, centre + side * (half(u) - 0.298), 2.666)
    conduit_bundle(1.465, 6.74, centre, 1.315)
    machinery(4.125, centre)
    bow_service(7.758, centre)
    for side in [-1, 1]:
        for a, b in zip(stations[1:], stations[2:]):
            beam(
                (a[0], centre + side * (a[1] - 0.465), 2.675),
                (b[0] - 0.05, centre + side * (b[1] - 0.465), 2.675),
                0.134,
                0.068,
                brass,
            )
    part = "Frame"
    left = [(x, centre - r) for x, r in stations]
    right = [(x, centre + r) for x, r in stations]
    socket_wall(1, 2, left[0], left[1], "South", PILOT_SILL, PILOT_HEADER)
    wall(left[1], left[2], "South", PILOT_SILL, PILOT_HEADER)
    wall(left[2], left[3], "Bow", 0.78, 2.431, True)
    wall(left[3], right[3], "Bow", 0.69, 2.431, True)
    wall(right[3], right[2], "Bow", 0.78, 2.431, True)
    wall(right[2], right[1], "North", PILOT_SILL, PILOT_HEADER)
    wall(right[1], (2.18, PILOT_PORT), "North", PILOT_SILL, PILOT_HEADER)
    # Painted corner guards lie on the two forward window sills.
    for side in [-1, 1]:
        a = (8.61, centre + side * 2.258)
        b = (10.387, centre + side * 0.951)
        guard((*a, -0.521), (*b, -0.521), (*b, 0.691), (*a, 0.691), -0.63, outward=(0, side, 0))
        for z in [-0.533, 0.716]:
            beam((*a, z), (*b, z), 0.13, 0.124, plate)


pilothouse()
