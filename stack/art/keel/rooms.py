# Shared by the cutaway and full hull builds. All dimensions are in metres.
def turned_pad(point, u, v, z, width, depth, height, finish, vertical=False):
    # Turned upholstery, bevelled welting and a lightly crowned
    # centre. Preserve the survey's cushion and headrest envelopes.
    span, thickness = (height, depth) if vertical else (depth, height)

    def section(t, scale):
        outline = []
        a, b = width * 0.5 * scale, span * 0.5 * scale
        r = min(a, b) * 0.39
        for j in range(4):
            sx = 1 if j in (0, 3) else -1
            sy = 1 if j < 2 else -1
            for k in range(4):
                angle = (j + k / 3) * pi * 0.5
                i = sx * (a - r) + r * cos(angle)
                l = sy * (b - r) + r * sin(angle)
                offset = t * thickness
                outline.append(
                    point(u + i, v + offset, z - l)
                    if vertical
                    else point(u + i, v + l, z + offset)
                )
        return outline

    rings = [
        section(t, s)
        for t, s in [
            (-0.5, 0.875),
            (-0.351, 0.973),
            (-0.06, 1),
            (0.153, 0.992),
            (0.371, 0.926),
            (0.5, 0.76),
        ]
    ]
    shape = loft(rings, finish)
    if shape:
        shape.smooth.update(range(len(shape.faces) - 80, len(shape.faces)))
    loft(
        [
            section(-0.119, 0.999),
            section(-0.093, 1.007),
            section(-0.048, 1.007),
            section(-0.017, 0.999),
        ],
        timber,
        False,
    )


def furnish_room(number, x, y, w, d, ports):
    """Fit an expansion bay in the assembly selected by the hull builder."""
    global wall_code

    # The object frame looks towards local -Y. All rotatable fittings, right
    # down to instrument needles, inherit the rotation of the workstation.
    class Mount:
        def __init__(self, u, v, a=0):
            self.x, self.y, self.a = x + u, y + v, a
            self.i = V((cos(a), sin(a), 0))
            self.j = V((-sin(a), cos(a), 0))

        def p(self, u, v, z):
            return (*local(self.x, self.y, self.a, u, v), z)

        def axis(self, a):
            return self.i * a[0] + self.j * a[1] + V(Z) * a[2]

        def b(self, u, v, z, length, depth, height, finish, edge=0, cut=0, turn=0):
            box(*self.p(u, v, z), length, depth, height, finish, edge, self.a + turn, cut)

        def c(self, u, v, z, radius, length, finish, axis=Z, sides=10, end=None):
            if sides == 10 and radius >= 0.048:
                sides = 20 if radius >= 0.15 else 14
            cyl(*self.p(u, v, z), radius, length, finish, self.axis(axis), sides, end)

        def lathe(self, pos, axis, profile, finish, sides=12, caps=True):
            lathe(self.p(*pos), self.axis(axis), profile, finish, sides, caps)

        def pipe(self, points, radius, finish, sides=6):
            path = [V(self.p(*p)) for p in points]
            chain(path, radius, finish, max(sides, 14 if radius >= 0.024 else 9))
            if radius >= 0.022:
                # A gland and a seal stop inside each end segment.
                for end, other in [(path[0], path[1]), (path[-1], path[-2])]:
                    stem = other - end
                    if stem.length < radius * 2:
                        continue
                    lathe(
                        end,
                        stem,
                        [
                            (0, radius * 0.98),
                            (0.11 * radius, radius * 1.29),
                            (0.76 * radius, radius * 1.29),
                            (0.91 * radius, radius * 0.98),
                        ],
                        iron if finish == foil else brass,
                        14,
                        False,
                    )

        def bar(self, start, end, width, depth, finish):
            beam(self.p(*start), self.p(*end), width, depth, finish)

        def oval(self, u, v, z, a, b, c, finish, sides=7):
            bulb(*self.p(u, v, z), a, b, c, finish, sides)

        def pad(self, u, v, z, width, depth, height, finish, vertical=False):
            turned_pad(self.p, u, v, z, width, depth, height, finish, vertical)

        def rim(self, pos, axis, r, thickness, depth, finish, sides=14):
            # An open bore is especially important on the scope and the dish.
            t = depth * 0.5
            self.lathe(
                pos,
                axis,
                [(-t, r), (t, r), (t, r - thickness), (-t, r - thickness), (-t, r)],
                finish,
                sides,
                False,
            )

        def line(self, v, a, b, width, finish):
            # Flush inlays on glass. The back is sealed by the instrument.
            du, dz = b[0] - a[0], b[1] - a[1]
            k = width * 0.5 / math.hypot(du, dz)
            put(
                [self.p(u - dz * s, v, z + du * s) for (u, z), s in ((a, -k), (b, -k), (b, k), (a, k))],
                [(0, 1, 2, 3)],
                finish,
            )

        def chart(self, u, v, z, width, height, kind, ink=teal):
            self.b(u, v, z, width, 0.116, height, heavy, 0.018)
            self.b(u, v - 0.062, z, width - 0.076, 0.025, height - 0.071, black, cut=0.03)
            self.b(u, v - 0.077, z, width - 0.116, 0.012, height - 0.12, glass, cut=0.025)
            # Recessed glass seal, service catches and a lipped glare hood.
            for sign in (-1, 1):
                self.b(u, v - 0.085, z + sign * (height * 0.5 - 0.058), width - 0.171, 0.014, 0.012, iron)
                self.b(u + sign * (width * 0.5 - 0.06), v - 0.085, z, 0.013, 0.014, height - 0.151, iron)
                self.b(
                    u + sign * (width * 0.5 - 0.016),
                    v - 0.008,
                    z - 0.036,
                    0.031,
                    0.12,
                    height * 0.282,
                    plate,
                    cut=0.006,
                )
            self.b(
                u, v - 0.055, z + height * 0.5 - 0.012, width - 0.09, 0.142, 0.026, coal, 0.005, cut=0.016
            )

            for sign in (-1, 1):
                for side in (-1, 1):
                    self.c(
                        u + sign * (width * 0.5 - 0.048),
                        v - 0.078,
                        z + side * (height * 0.5 - 0.042),
                        0.011,
                        0.009,
                        brass,
                        Y,
                        8,
                    )
            for k in range(5):
                self.b(
                    u + width * 0.31 + k * 0.036,
                    v - 0.08,
                    z - height * 0.5 + 0.033,
                    0.022,
                    0.009,
                    0.012,
                    teal if k == 3 else plate,
                )

            # Low contrast gradations on the glass, aligned to the monitor.
            def point(U, H):
                return (u + U * (width - 0.17), z + H * (height - 0.18))

            def trace(path, weight=0.014, colour=ink, offset=0.089):
                for a, b in zip(path, path[1:]):
                    self.line(v - offset, point(*a), point(*b), weight, colour)

            for col in (-0.36, -0.24, -0.12, 0, 0.12, 0.24, 0.36):
                trace([(col, -0.41), (col, 0.41)], 0.004, sea, 0.084)
            for row in (-0.32, 0, 0.32):
                trace([(-0.46, row), (0.46, row)], 0.01, sea, 0.085)
            if kind in ("course", "stars", "dial"):
                ratio = (height - 0.18) / (width - 0.17)
                for radius in (0.22, 0.42):
                    trace(
                        [(cos(i * pi / 10) * radius * ratio, sin(i * pi / 10) * radius) for i in range(21)],
                        0.012,
                        cold,
                    )
                trace(
                    [(-0.44, -0.27), (-0.21, 0.06), (-0.08, -0.01), (0.08, 0.23), (0.38, 0.33)],
                    0.019,
                    ink,
                    0.092,
                )
                for t, h in [(-0.37, -0.16), (0.08, 0.23), (0.34, -0.12), (-0.21, 0.06), (0.21, 0.04)]:
                    a, b = point(t, h)
                    self.c(a, v - 0.098, b, 0.025, 0.012, amber, Y, 6)
                if kind == "dial":
                    trace([(0, 0), (0.25, 0.28)], 0.045, red, 0.1)
            elif kind == "trade":
                for j, h in enumerate(
                    (-0.13, -0.19, 0.05, 0.16, 0.02, -0.16, 0.04, 0.15, 0.26, 0.18, 0.31)
                ):
                    t = (j - 5) * 0.084
                    colour = teal if j not in (1, 4, 5, 9) else red
                    # Split the wick at both ends of the candle. Sharing
                    # a plane with the body would shimmer under orbit.
                    trace([(t, h - 0.14), (t, h - 0.079)], 0.012, colour, 0.092)
                    trace([(t, h + 0.071), (t, h + 0.15)], 0.012, colour, 0.092)
                    trace([(t, h - 0.079), (t, h + 0.071)], width * 0.034, colour, 0.092)
            else:
                values = (0, 0, 0.07, -0.08, 0.4, -0.35, 0, 0.02, 0, 0.04, -0.09, 0.25, -0.26, 0.04, 0)
                trace([((i - 7) * 0.063, h) for i, h in enumerate(values)], 0.019)
            for i in range(4):
                trace(
                    [(-0.45 + i * 0.048, -0.44), (-0.422 + i * 0.048, -0.44)],
                    0.017,
                    amber if not i else cold,
                )

    room_frame = Mount(0, 0)
    B = room_frame.b
    C = room_frame.c
    back = d * 0.5 - 0.32
    end = w * 0.5 - 0.37
    north = [px - x for px, py in ports if py - y > d * 0.43]
    south = [px - x for px, py in ports if py - y < -d * 0.43]
    # Lights have an actual housing, lens and end clamps, recessed into the
    # rear rib. Keep them clear of the offset helm and navigation hatches.
    cool = number in (9, 14, 15, 16, 21)
    wall_code = 3
    for side in (-1, 1):
        u = side * 1.86
        if (number == 26 and side > 0) or any(abs(u - t) < 1.62 for t in north):
            continue
        B(u, back + 0.03, 2.191, 1.88, 0.24, 0.122, coal, cut=0.047)
        B(u, back - 0.062, 2.13, 1.673, 0.077, 0.048, teal if cool else warm)
        for sign in (-1, 1):
            B(u + sign * 0.887, back, 2.16, 0.087, 0.27, 0.18, brass)
        area(
            x + u,
            y + 1.027,
            2.307,
            2.106,
            36 if cool else 43,
            "b6e7ff" if cool else "ffba72",
            (x + u * 0.88, y + 0.434, 0.38),
            0.81,
        )
    wall_code = 0
    if len(north) and north[0] < -1.3:
        lamp(x - 1.8, y - 1.15, 1.25, "81cfff", 17, 0.4)
    elif north and north[0] > 1.3:
        lamp(x + 1.13, y - 1.29, 2.117, "ffc477", 36, 0.52)

    def seat(u, v, angle=0, high=False, upholstery=leather):
        a = Mount(u, v, angle)
        a.c(0, 0, 0.092, 0.263, 0.094, coal, sides=8, end=0.203)
        a.c(0, 0, 0.274, 0.081, 0.31, rib, sides=8)
        a.b(0, 0, 0.444, 0.541, 0.512, 0.113, heavy, cut=0.08)
        a.pad(0, 0, 0.526, 0.513, 0.485, 0.118, upholstery)
        a.c(0, 0, 0.151, 0.129, 0.039, brass, sides=18)
        a.c(0, 0, 0.362, 0.106, 0.114, iron, sides=18)
        a.c(0, 0, 0.31, 0.113, 0.024, foil, sides=18)
        a.b(0, 0.243, 0.505, 0.388, 0.017, 0.018, timber)
        for side in (-1, 1):
            a.b(0.252 * side, 0, 0.506, 0.013, 0.399, 0.016, timber)
            a.c(0.14 * side, 0.14, 0.126, 0.018, 0.012, rib, sides=6)
        if high:
            for side in (-1, 1):
                a.b(side * 0.166, -0.117, 0.873, 0.013, 0.013, 0.374, timber)
                a.b(side * 0.293, 0, 0.784, 0.089, 0.337, 0.039, leather, 0.013)
                a.c(side * 0.305, -0.226, 0.591, 0.031, 0.014, iron, X, 8)
            a.b(0, -0.286, 0.894, 0.268, 0.024, 0.237, heavy, 0.008)
            for k in range(4):
                a.b(0, -0.302, 0.823 + 0.046 * k, 0.217, 0.012, 0.019, black)
            a.b(0, -0.233, 0.819, 0.512, 0.108, 0.673, coal, 0.029)
            a.pad(0, -0.178, 0.861, 0.444, 0.112, 0.508, upholstery, True)
            a.pad(0, -0.221, 1.158, 0.354, 0.163, 0.156, leather, True)
            for sign in (-1, 1):
                a.b(sign * 0.163, -0.297, 0.902, 0.032, 0.021, 0.428, plate, 0.004)
                for h in [0.746, 1.076]:
                    a.c(sign * 0.163, -0.313, h, 0.016, 0.014, brass, Y, 8)
                a.c(sign * 0.291, -0.226, 0.591, 0.033, 0.018, foil, X, 12)
                a.c(sign * 0.303, -0.226, 0.591, 0.014, 0.008, coal, X, 6)
            a.b(0, -0.301, 1.035, 0.161, 0.012, 0.027, brass, cut=0.007)
            a.b(0, -0.309, 1.035, 0.089, 0.007, 0.011, black)
            for side in (-1, 1):
                a.bar((side * 0.293, -0.185, 0.498), (side * 0.293, 0.057, 0.739), 0.065, 0.06, iron)
                a.b(side * 0.293, 0, 0.739, 0.086, 0.334, 0.062, plate)
                a.c(side * 0.269, -0.226, 0.591, 0.061, 0.035, brass, X, 8)

    def counter(a, length, depth=0.67, top=0.91, finish=plate, doors=0):
        a.b(0, 0, top - 0.064, length, depth, 0.128, heavy, 0.022, cut=0.047)
        a.b(0, 0, top + 0.005, length - 0.057, depth - 0.044, 0.026, finish, cut=0.041)
        a.b(0, -depth / 2 - 0.003, top - 0.033, length - 0.148, 0.01, 0.017, brass)
        for side in (-1, 1):
            for back in (-1, 1):
                a.c(
                    side * (length * 0.5 - 0.061),
                    back * (depth * 0.5 - 0.051),
                    top + 0.019,
                    0.014,
                    0.005,
                    iron,
                    sides=8,
                )
            a.b(side * (length * 0.5 - 0.017), 0.006, top - 0.048, 0.033, depth - 0.076, 0.11, iron, 0.007)
        if finish in (wood, timber):
            for k in (-1, 1):
                a.b(0, k * depth / 6, top + 0.0187, length - 0.074, 0.007, 0.002, coal)
        if doors:
            a.b(0, 0, top * 0.5 - 0.025, length - 0.097, depth - 0.078, top - 0.139, coal, cut=0.034)
            span = (length - 0.137) / doors
            for i in range(doors):
                k = (i - (doors - 1) / 2) * span
                a.b(k, -depth * 0.5 + 0.019, top * 0.464, span - 0.034, 0.064, top - 0.258, iron, cut=0.025)
                a.b(k, -depth * 0.5 - 0.025, top - 0.274, span * 0.44, 0.056, 0.05, brass)
                a.b(k, -depth * 0.5 - 0.021, 0.246, span * 0.58, 0.029, 0.033, black)
                for sign in (-1, 1):
                    a.b(
                        k + sign * span * 0.181,
                        -depth * 0.5 - 0.029,
                        top - 0.278,
                        0.038,
                        0.068,
                        0.083,
                        heavy,
                        0.006,
                    )
                    a.c(
                        k + sign * span * 0.181,
                        -depth * 0.5 - 0.068,
                        top - 0.276,
                        0.012,
                        0.007,
                        brass,
                        Y,
                        6,
                    )
                for j in range(3):
                    a.b(k, -depth / 2 - 0.019, 0.315 + 0.027 * j, span * 0.376, 0.012, 0.011, coal)
        else:
            for sign in (-1, 1):
                k = (length * 0.5 - 0.122) * sign
                for s in (-1, 1):
                    a.b(k, s * (depth * 0.5 - 0.083), top * 0.5 - 0.023, 0.083, 0.072, top - 0.128, iron)
                a.b(k, 0, 0.133, 0.092, depth - 0.053, 0.086, brass)
                a.bar((k, 0, top - 0.394), (k - 0.178 * sign, 0, top - 0.11), 0.063, 0.062, coal)
            a.b(0, depth * 0.33, top - 0.206, length - 0.16, 0.064, 0.17, timber)

    def controls(a, k, v, z, span):
        a.b(k, v, z, span, 0.267, 0.04, black, cut=0.036)
        pitch = span * 0.64 / 12
        for j in range(3):
            for col in range(12):
                if not j and col in (4, 5, 6, 7):
                    continue
                wide = not j and col == 3
                u = k - span * 0.399 + (col + (2.5 if wide else 0.5)) * pitch
                tint = blue if col == 0 else (rib if j == 2 or wide else iron)
                y0 = v + 0.067 * (j - 1)
                width = pitch * (4.9 if wide else 0.86)
                # The three splayed courses share the original typing
                # height. Moving a keycap must not move the crew IK target.
                loft(
                    [
                        [
                            a.p(u + dx, y0 + dy, z + lift)
                            for dx, dy in corners(width - shrink, 0.053 - shrink, 0)
                        ]
                        for lift, shrink in [(0.018, 0), (0.042, 0.004), (0.0495, 0.009)]
                    ],
                    tint,
                )
                if not wide:
                    tag = black if j == 2 else chalk
                    a.b(u, y0 + 0.004, z + 0.0504, 0.285 * pitch, 0.005, 0.0017, tag)
                    if col % 3:
                        a.b(u + 0.008, y0 - 0.005, z + 0.0504, 0.004, 0.01, 0.0017, tag)
        for j in range(3):
            a.b(
                k + span * 0.37,
                v + 0.077 * (j - 1),
                z + 0.036,
                span * 0.128,
                0.042,
                0.041,
                [amber, sea, red][j],
            )

    # A complete workstation includes its chair, controls, monitor and cable
    # loom. The seat key uses the same ordinal as the crew's seat survey.
    desks = 0

    def desk(u, v, angle, width, mode, seat_back=True, ink=teal):
        nonlocal desks
        code = {2: 7, 4: 9, 5: 4, 6: 10, 7: 11, 8: 12, 14: 13, 23: 14}[number] + desks
        key = f"terminal-{desks + 1}" if number == 5 else f"desk-{number:02d}-{desks + 1}"
        with furnishing(code, key, (x + u, y + v), (f"stool-{number}-{desks}",)):
            workstation(u, v, angle, width, mode, seat_back, ink)
            if number == 2:
                panel = Mount(u, v, angle)
                for s in (-1, 1):
                    panel.pipe(
                        [(s * 0.473, -0.226, 0.92), (s * 0.473, -0.253, 1.099), (s * 0.352, -0.253, 1.169)],
                        0.029,
                        brass,
                    )
                panel.c(0, -0.278, 1.122, 0.063, 0.25, coal, X, 8)
        desks += 1

    def workstation(u, v, angle, width, mode, seat_back, ink):
        a = Mount(u, v, angle)
        counter(a, width, 0.674, 0.901, iron)
        a.b(0, 0.209, 1.13, 0.179, 0.126, 0.431, plate, 0.011)
        a.b(0, 0.209, 0.937, 0.306, 0.193, 0.042, heavy, 0.008, cut=0.032)
        for side in (-1, 1):
            a.c(0.12 * side, 0.172, 0.962, 0.012, 0.011, rib, sides=6)
            a.b(0.107 * side, 0.189, 1.024, 0.033, 0.068, 0.131, coal, 0.005)
        a.b(0, 0.134, 0.999, 0.104, 0.024, 0.036, black, cut=0.009)
        a.b(0, 0.118, 0.999, 0.063, 0.009, 0.009, teal)
        a.chart(0, 0.173, 1.446, width - 0.114, 0.787, mode, ink)
        with close_surface(1.55):
            controls(a, -0.058, -0.138, 0.936, width * 0.727)
        for sign in (-1, 1):
            a.b(sign * (width * 0.5 - 0.088), 0.057, 0.951, 0.09, 0.437, 0.077, brass, cut=0.025)
            side = sign * (width * 0.5 - 0.088)
            a.b(side, 0.071, 0.991, 0.057, 0.284, 0.008, heavy, cut=0.014)
            for index in range(7):
                a.b(side, -0.029 + index * 0.032, 0.996, 0.041, 0.011, 0.006, plate)
            for offset in (-0.118, 0.237):
                a.c(side, offset, 0.991, 0.013, 0.009, foil, Z, 6)
        a.pipe(
            [
                (-0.093, 0.206, 1.28),
                (-0.16, 0.237, 1.196),
                (-0.12, 0.259, 0.984),
                (-0.216, 0.351, 0.926),
                (-0.276, 0.331, 0.531),
                (-0.112, 0.217, 0.356),
            ],
            0.019,
            cord,
        )
        a.c(width * 0.39, -0.213, 0.948, 0.065, 0.046, heavy, sides=18)
        a.c(width * 0.39, -0.213, 0.976, 0.041, 0.023, foil, sides=16)
        a.c(width * 0.39, -0.213, 0.964, 0.051, 0.009, brass, sides=20)
        for n in range(7):
            tick = -pi * 0.819 + n * pi * 0.26
            a.b(
                width * 0.39 + 0.056 * cos(tick),
                -0.213 + 0.056 * sin(tick),
                0.972,
                0.011,
                0.004,
                0.003,
                chalk,
                turn=tick,
            )
        a.b(width * 0.39, -0.194, 0.991, 0.009, 0.029, 0.007, red)
        reach = 0.557 if number == 6 else 0.758
        seat(u + sin(angle) * reach, v - cos(angle) * reach, angle, seat_back)

    def parcel(u, v, z, width, depth, height, finish=iron, angle=0):
        a = Mount(u, v, angle)
        a.b(0, 0, z + height * 0.5, width, depth, height, finish, cut=0.056)
        a.b(0, 0, z + height - 0.025, width + 0.024, depth + 0.023, 0.093, plate, cut=0.066)
        for sign in (-1, 1):
            k = sign * width * 0.327
            a.b(k, 0, z + height * 0.5, 0.075, depth + 0.044, height + 0.058, coal)
            a.b(k, -depth * 0.5 - 0.028, z + height * 0.641, 0.091, 0.024, 0.115, brass)
        a.b(0, -depth * 0.5 - 0.016, z + height * 0.504, width * 0.31, 0.035, 0.104, black)
        a.b(0, -depth * 0.5 - 0.036, z + height * 0.526, width * 0.207, 0.011, 0.036, chalk)
        for i in range(7):
            a.b(
                (i - 3) * width * 0.021,
                -depth * 0.5 - 0.043,
                z + height * 0.526,
                width * (0.008 if i % 3 else 0.014),
                0.005,
                0.026,
                coal,
            )
        for sign in (-1, 1):
            a.b(0, sign * depth * 0.322, z + height + 0.025, width * 0.43, 0.061, 0.025, coal, cut=0.009)
            a.c(sign * width * 0.327, -depth * 0.5 - 0.045, z + height * 0.64, 0.019, 0.012, iron, Y, 8)

    def flask(a, u, v, z, r, finish, cap=brass):
        a.lathe(
            (u, v, z),
            Z,
            [
                (0, 0.75 * r),
                (0.05 * r, 0.87 * r),
                (0.22 * r, r),
                (2.25 * r, r),
                (2.41 * r, 0.966 * r),
                (2.72 * r, 0.639 * r),
                (2.89 * r, 0.48 * r),
                (3.36 * r, 0.48 * r),
            ],
            finish,
            16,
        )
        a.c(u, v, z + 3.42 * r, r * 0.547, r * 0.353, cap, sides=14)
        a.c(u, v, z + 3.164 * r, r * 0.521, r * 0.087, iron, sides=14)
        a.b(u, v - r * 0.984, z + r * 1.356, r * 0.854, r * 0.095, r * 0.562, linen, cut=r * 0.033)
        a.b(u, v - r * 1.036, z + r * 1.406, r * 0.508, r * 0.035, r * 0.068, heavy)

    def mug_at(a, u, v, z):
        a.lathe(
            (u, v, z),
            Z,
            [
                (0, 0.059),
                (0.012, 0.073),
                (0.156, 0.077),
                (0.164, 0.082),
                (0.172, 0.078),
                (0.171, 0.072),
                (0.161, 0.071),
                (0.127, 0.066),
            ],
            cup,
            28,
        )
        a.c(u, v, z + 0.136, 0.068, 0.007, timber, sides=28)
        for h in (0.022, 0.148):
            a.rim((u, v, z + h), Z, 0.078, 0.004, 0.006, sea, 28)
        a.pipe(
            [
                (u + 0.066 + 0.062 * sin(k * pi / 10), v, z + 0.088 + 0.054 * cos(k * pi / 10))
                for k in range(11)
            ],
            0.011,
            cup,
            8,
        )

    def plant(a, u, v, z, r):
        a.c(u, v, z + r * 0.61, r * 0.737, 1.22 * r, timber, sides=16, end=r)
        a.c(u, v, z + 1.21 * r, r * 1.092, 0.19 * r, brass, sides=16)
        a.c(u, v, z + 1.31 * r, r * 0.88, 0.027, cord, sides=16)
        for i in range(13):
            angle = i * 2.4
            f = V((cos(angle), sin(angle), 0))
            t = V((-f.y, f.x, 0)) * r * 0.243
            foot = V((u, v, z + r * 1.31))
            tip = foot + f * (r * (0.54 + i * 0.086)) + V(Z) * r * (3.21 - 0.216 * i)
            leaf(foot, tip, t, r * 0.37, greens[i % 5], a.p)

    def bench(u, v, length, angle=0, finish=leather):
        a = Mount(u, v, angle)
        a.b(0, 0, 0.263, length, 0.669, 0.417, timber, cut=0.098)
        a.b(0, 0.268, 0.694, length, 0.204, 0.843, finish, 0.063)
        count = max(2, round(length / 0.647))
        for i in range(count):
            x0 = (i - (count - 1) * 0.5) * length / count
            a.pad(x0, -0.07, 0.505, length / count - 0.032, 0.556, 0.173, finish)
            a.pad(x0, 0.127, 0.852, length / count - 0.057, 0.167, 0.465, finish, True)
            a.b(x0, -0.349, 0.506, length / count - 0.108, 0.009, 0.014, timber)
            for side in (-1, 1):
                a.c(x0 + side * length / count * 0.21, 0.041, 0.856, 0.019, 0.015, finish, Y, 12)
                a.b(x0 + side * (length / count * 0.5 - 0.076), 0.044, 0.851, 0.009, 0.011, 0.384, timber)
        for side in (-1, 1):
            a.b(side * length * 0.482, 0, 0.584, 0.138, 0.722, 0.33, wood, 0.036)

    def scope(u, v, z, r):
        # Recessed optical chart on the back wall.
        C(u, v, z, r, 0.09, brass, Y, 20)
        C(u, v - 0.048, z, r * 0.874, 0.03, glass, Y, 20)
        room_frame.rim((u, v - 0.071, z), Y, r * 0.879, 0.043, 0.066, rib, 20)
        for i in range(16):
            a = i * 2.4
            C(
                u + r * 0.77 * cos(a) * (0.35 + i * 0.04),
                v - 0.071,
                z + r * 0.731 * sin(a),
                0.012 + (i % 4) * 0.004,
                0.008,
                teal if i % 3 else warm,
                Y,
                5,
            )

    def rack(u, v, angle=0, finish=blue):
        a = Mount(u, v, angle)
        a.b(0, 0, 1.071, 0.889, 0.794, 2.063, heavy, 0.037, cut=0.058)
        a.b(0, -0.408, 1.082, 0.792, 0.061, 1.823, black, cut=0.023)
        for i in range(8):
            z = 0.298 + 0.217 * i
            a.b(0, -0.449, z, 0.739, 0.051, 0.169, iron)
            a.b(-0.082, -0.478, z, 0.467, 0.011, 0.086, cord)
            for slot in range(6):
                a.b(
                    -0.274 + slot * 0.072,
                    -0.487,
                    z,
                    0.051,
                    0.014,
                    0.021,
                    finish if (i + slot) % 7 else cold,
                )
            for latch in (-1, 1):
                a.b(latch * 0.335, -0.483, z, 0.024, 0.032, 0.102, rib)
            a.b(0.273, -0.489, z, 0.079, 0.022, 0.045, amber if i % 5 == 1 else teal)
        for sign in (-1, 1):
            a.b(sign * 0.439, 0, 1.069, 0.043, 0.594, 1.84, plate)
        a.b(0, 0, 2.106, 0.554, 0.589, 0.033, black)
        for j in (-1, 0, 1):
            a.b(0, j * 0.14, 2.135, 0.496, 0.043, 0.061, plate)

    def wheel(u, v, z, r, finish=brass):
        C(u, v, z, 0.091, 0.18, coal, Y, 8)
        room_frame.rim((u, v - 0.097, z), Y, r, 0.051, 0.062, finish, 14)
        for i in range(3):
            t = i * tau / 3
            room_frame.bar(
                (u, v - 0.096, z),
                (u + r * 0.92 * cos(t), v - 0.096, z + r * 0.92 * sin(t)),
                0.046,
                0.04,
                finish,
            )

    def carrier(u, v, angle=0):
        # Pallet mover with a low pair of forks and a hinged tiller.
        a = Mount(u, v, angle)
        a.b(0, 0.192, 0.273, 0.852, 0.61, 0.438, paint, 0.054)
        a.b(0, 0.122, 0.504, 0.685, 0.356, 0.064, coal, cut=0.069)
        for s in (-1, 1):
            a.b(s * 0.254, -0.166, 0.17, 0.167, 0.883, 0.123, gold, cut=0.053)
            for k in (0.233, -0.447):
                a.c(s * (0.401 if k > 0 else 0.27), k, 0.176, 0.144 if k > 0 else 0.105, 0.105, cord, X, 10)
                a.c(s * (0.459 if k > 0 else 0.327), k, 0.176, 0.074, 0.013, rib, X, 8)
        a.bar((0, 0.277, 0.446), (0, 0.438, 1.052), 0.079, 0.073, coal)
        a.b(0, 0.441, 1.054, 0.591, 0.098, 0.073, rubber, cut=0.032)
        a.b(0, 0.406, 0.941, 0.201, 0.116, 0.16, plate, cut=0.036)
        a.b(0, -0.122, 0.369, 0.348, 0.04, 0.058, warm)

    def orb(u, v, h, r):
        # A small mechanical orrery with three tilted orbits.
        C(u, v, h + 0.073, r, 0.143, heavy, sides=14)
        C(u, v, h + 0.149, r * 0.89, 0.052, brass, sides=14)
        C(u, v, h + 0.181, r * 0.812, 0.018, sea, sides=14)
        C(u, v, h + 0.397, 0.044, 0.437, rib, sides=8)
        centre = (u, v, h + 0.619)
        room_frame.oval(*centre, 0.109, 0.109, 0.109, warm)
        for i, a in enumerate((0.28, -0.46, 0.67)):
            radius = r * (0.94 - 0.184 * i)
            axis = (sin(a), -0.22, cos(a))
            room_frame.rim(centre, axis, radius, 0.017, 0.021, brass if i == 1 else cold, 16)
            t = V((0, cos(a), 0.22)).normalized() * (radius if i != 1 else -radius)
            room_frame.oval(*(V(centre) + t), 0.052, 0.052, 0.052, teal if i != 1 else amber, 6)

    if number == 2:
        # The offset port to the original cabin opens on the left of the helm.
        for i, a in enumerate((-0.085, 0.101)):
            u = 0.621 + i * 1.536
            desk(u, 1.774, a, 1.444, "course" if i == 0 else "stars", ink=amber)
        # Rail-mounted navigational instruments on the opposite side.
        counter(Mount(-1.606, -1.466), 2.03, 0.937, 0.737, timber)
        orb(-1.679, -1.48, 0.757, 0.441)
        for i in range(3):
            B(-1.018, -1.413, 0.771 + i * 0.026, 0.427, 0.467, 0.025, linen, turn=0.068 * i)
        B(-1.043, -1.477, 0.861, 0.052, 0.291, 0.031, brass, turn=0.44)
        bench(1.713, -1.721, 2.57, pi)
        parcel(-2.926, 1.035, 0.073, 0.45, 0.584, 0.67, blue)
        room_frame.b(2.941, -0.968, 0.328, 0.366, 0.53, 0.58, heavy, cut=0.07)
        C(2.937, -0.968, 0.698, 0.119, 0.209, amber)

    elif number == 4:
        desk(1.916, 1.777, 0, 2.372, "stars", False)
        # Shelved source archive, with tabbed binders and a microfilm reader.
        a = Mount(-1.923, 1.837)
        counter(a, 2.376, 0.569, 0.819, wood, 4)
        a.b(0, 0.236, 1.389, 2.361, 0.07, 1.301, coal)
        for i in range(3):
            a.b(0, 0, 0.87 + i * 0.537, 2.417, 0.454, 0.067, timber, cut=0.024)
        for side in (-1, 0, 1):
            a.b(side * 1.146, 0, 1.39, 0.059, 0.464, 1.087, plate)
        for j in range(2):
            for i in range(15):
                u = (i - 7) * 0.142
                if not u:
                    continue
                h = 0.287 + ((i * 7 + j * 3) % 5) * 0.034
                a.b(
                    u,
                    -0.024,
                    0.906 + j * 0.536 + h / 2,
                    0.12,
                    0.328,
                    h,
                    (wood, leather, blue, blanket, clay)[(i + 2 * j) % 5],
                )
                a.b(u, -0.194, 1.047 + j * 0.536, 0.072, 0.021, 0.073, chalk)
        table = Mount(-1.844, -1.411, 0.012)
        counter(table, 2.339, 1.012, 0.843, timber)
        table.b(-0.656, 0.08, 1.02, 0.907, 0.646, 0.319, coal, 0.024)
        for s in (-1, 1):
            table.c(-0.636 + s * 0.213, 0.016, 1.216, 0.178, 0.07, foil, sides=12)
            table.c(-0.636 + s * 0.213, 0.016, 1.261, 0.085, 0.03, black, sides=10)
        for i in range(4):
            table.b(0.577, 0.04, 0.87 + 0.029 * i, 0.997, 0.605, 0.029, linen, turn=0.057 * i)
        for i in range(4):
            table.b(0.54, -0.126 + 0.092 * i, 0.98, 0.614 - 0.091 * (i % 2), 0.02, 0.011, timber)
        mug_at(table, 0.979, 0.241, 0.861)
        seat(1.006, -1.719, pi / 2)
        parcel(2.518, -1.723, 0.071, 0.974, 0.845, 0.688, timber)
        plant(room_frame, 2.532, -1.728, 0.794, 0.212)

    elif number == 5:
        # Book of orders across three angled terminals. Bars are modelled
        # on the panel surface, so they remain aligned from every camera.
        for i in range(3):
            desk((i - 1) * 1.907, 1.765, 0.106 * (i - 1), 1.77, "trade")
        B(0, 2.029, 1.975, 5.771, 0.13, 0.181, black, cut=0.056)
        for i in range(27):
            offset = (i - 13) * 0.199
            B(
                offset,
                1.948,
                1.952 + 0.025 * sin(i * 2.77),
                0.146,
                0.031,
                0.039,
                (cold, sea, teal, amber, sea, red)[i % 6],
            )
        ux = -1.873
        t = Mount(ux, -1.685, pi)
        counter(t, 2.397, 0.718, 0.813, wood, 3)
        controls(t, -0.314, -0.018, 0.853, 1.204)
        for i in range(4):
            t.b(
                0.717,
                0.009,
                0.845 + i * 0.047,
                0.54,
                0.46,
                0.046,
                cup if i % 2 else leather,
                turn=0.061 * i,
            )
        # A printer with a curled strip of receipts.
        shift = max(south, default=0)
        t = Mount(2.083 + shift * 0.26, -1.417)
        counter(t, 1.386, 0.775, 0.712, plate, 2)
        t.b(0, 0, 0.91, 1.086, 0.521, 0.397, heavy, 0.034)
        t.c(0, -0.096, 1.113, 0.163, 0.757, linen, X)
        t.b(0, -0.248, 0.984, 0.615, 0.051, 0.289, linen)
        for j in range(3):
            t.b(0.023, -0.278, 0.929 + 0.061 * j, 0.395, 0.019, 0.023, timber)

    elif number == 6:
        desk(1.656, 1.906, 0, 1.973, "dial", True, amber)
        # Limit board, three mechanical gauges and a bank of cutout switches.
        B(-2.058, 1.866, 1.061, 2.211, 0.53, 2.048, coal, 0.027)
        B(-2.058, 1.579, 1.495, 2.071, 0.111, 0.848, iron, 0.024)
        for i in range(3):
            u = -2.719 + i * 0.658
            C(u, 1.499, 1.524, 0.298, 0.107, brass, Y, 14)
            C(u, 1.432, 1.524, 0.242, 0.043, glass, Y, 14)
            for k in range(8):
                t = pi * (0.04 + k * 0.129)
                room_frame.line(
                    1.408,
                    (u + 0.159 * cos(t), 1.524 + 0.159 * sin(t)),
                    (u + 0.215 * cos(t), 1.524 + 0.215 * sin(t)),
                    0.022,
                    red if k < 2 else amber,
                )
            t = pi * (0.216 + i * 0.252)
            room_frame.line(1.403, (u, 1.524), (u + 0.195 * cos(t), 1.524 + 0.195 * sin(t)), 0.026, teal)
            C(u, 1.398, 1.524, 0.042, 0.029, plate, Y, 6)
        for i in range(8):
            u = -2.932 + i * 0.249
            B(u, 1.58, 0.746, 0.177, 0.091, 0.451, black)
            room_frame.bar((u, 1.523, 0.712), (u, 1.389, 0.574 if i == 2 else 0.875), 0.039, 0.048, rib)
            B(u, 1.378, 0.57 if i == 2 else 0.884, 0.146, 0.091, 0.085, red if i == 2 else paint)
        counter(Mount(-1.697, -1.276), 2.112, 1.123, 0.742, plate)
        C(-1.689, -1.291, 0.785, 0.478, 0.053, glass, sides=16)
        for r, m in ((0.432, amber), (0.331, red), (0.23, cold)):
            room_frame.rim((-1.689, -1.291, 0.819), Z, r, 0.021, 0.019, m, 16)
        seat(-2.13, -1.991, 0)
        rack(2.642, -1.527, pi, red)
        parcel(1.544, -1.456, 0.066, 0.857, 0.872, 0.658, heavy)

    elif number == 7:
        desk(-1.916, 1.759, 0, 2.187, "wave")
        # Copper receiving dish. A spun reflector, feed tripod and azimuth yoke.
        u, v = 1.866, 1.557
        C(u, v, 0.161, 0.651, 0.231, coal, sides=16, end=0.603)
        C(u, v, 0.292, 0.545, 0.096, brass, sides=16)
        C(u, v, 0.58, 0.263, 0.601, iron, sides=10, end=0.19)
        for s in (-1, 1):
            room_frame.bar((u + s * 0.142, v, 0.398), (u + s * 0.566, v, 0.856), 0.12, 0.121, plate)
            room_frame.bar((u + s * 0.566, v, 0.829), (u + s * 0.566, v, 1.184), 0.115, 0.102, iron)
        C(u, v, 1.16, 0.117, 1.342, brass, X, 10)
        base = V((u, v, 1.187))
        dish_start = len(groups["Room07"].verts)
        normal = V((-0.25, -0.676, 0.697)).normalized()
        room_frame.lathe(
            base,
            normal,
            [
                (-0.101, 0.123),
                (-0.059, 0.367),
                (0.127, 0.781),
                (0.38, 1.069),
                (0.408, 1.026),
                (0.186, 0.763),
                (0.019, 0.342),
                (0.015, 0.117),
            ],
            foil,
            18,
        )
        room_frame.rim(base + normal * 0.378, normal, 1.105, 0.06, 0.077, brass, 18)
        a, b, c = axes(normal)
        for j in range(9):
            spoke = b * cos(j * tau / 9) + c * sin(j * tau / 9)
            room_frame.pipe(
                [
                    base + normal * 0.015,
                    base + normal * 0.198 + spoke * 0.756,
                    base + normal * 0.409 + spoke * 1.048,
                ],
                0.017,
                heavy,
                5,
            )
            if j % 3 == 0:
                room_frame.pipe([base + normal * 0.404 + spoke * 0.97, base + normal * 1.097], 0.023, brass)
        C(*(base + normal * 1.124), 0.119, 0.27, black, normal, 10)
        C(*(base + normal * 1.259), 0.103, 0.047, teal, normal, 10)
        # Match the reflector diameter to the clear aisle below its azimuth axis.
        pivot = V(room_frame.p(*base))
        verts = groups["Room07"].verts
        for idx in range(dish_start, len(verts)):
            verts[idx] = tuple(pivot + (V(verts[idx]) - pivot) * 0.846)
        rack(-2.674, -1.434, pi)
        radio = Mount(-1.416, -1.447)
        counter(radio, 1.539, 0.819, 0.766, iron, 2)
        for i in range(2):
            radio.b(0, 0.028, 0.924 + i * 0.309, 1.177, 0.503, 0.283, coal, cut=0.038)
            radio.b(-0.141, -0.232, 0.936 + i * 0.309, 0.662, 0.048, 0.133, sea)
            for k in range(5):
                radio.b(
                    -0.38 + k * 0.12,
                    -0.262,
                    0.935 + i * 0.309,
                    0.024,
                    0.016,
                    0.086 if k % 2 else 0.045,
                    amber,
                )
            radio.c(0.377, -0.25, 0.925 + i * 0.309, 0.099, 0.067, rib, Y, 8)

    elif number == 8:
        # A meridian cage with the front two bays open for the eyepiece.
        u, v = end - 1.258, -0.663
        radius = 1.194
        C(u, v, 0.131, radius, 0.176, coal, sides=20)
        room_frame.rim((u, v, 0.248), Z, radius, 0.096, 0.097, brass, 20)
        room_frame.rim((u, v, 0.372), Z, radius * 0.968, 0.065, 0.159, plate, 20)
        for i in range(5):
            t = -0.254 + i * 0.713
            c = cos(t)
            s = sin(t)
            path = [(u + radius * 0.954 * c, v + radius * 0.954 * s, 0.302)]
            path.extend(
                (u + c * radius * 0.968 * cos(a), v + s * radius * 0.968 * cos(a), 1.01 + 1.235 * sin(a))
                for a in (0, 0.37, 0.761, 1.168, 1.47)
            )
            for a, b in zip(path, path[1:]):
                room_frame.bar(a, b, 0.062, 0.084, iron)
        C(u, v, 2.247, 0.174, 0.077, brass)
        C(u, v, 0.464, 0.584, 0.436, iron, sides=12, end=0.394)
        C(u, v, 0.872, 0.141, 0.611, brass)
        C(u, v, 1.13, 0.22, 0.851, heavy, Y)
        t = V((0.781, 0.271, 0.56)).normalized()
        origin = V((u, v, 1.363))
        room_frame.lathe(
            origin,
            t,
            [
                (-1.15, 0.063),
                (-0.94, 0.078),
                (-0.86, 0.126),
                (-0.61, 0.126),
                (-0.52, 0.175),
                (0.65, 0.193),
                (0.74, 0.261),
                (0.977, 0.261),
            ],
            brass,
            14,
        )
        for s, r in ((-0.798, 0.155), (-0.44, 0.205), (0.02, 0.217), (0.393, 0.214), (0.901, 0.278)):
            C(*(origin + t * s), r, 0.071, coal, t, 14)
        C(*(origin + t * 0.984), 0.236, 0.027, glass, t, 14)
        C(*(origin + t * 1.006), 0.174, 0.027, cold, t, 14)
        C(*(origin - t * 1.152), 0.097, 0.135, cord, t, 10)
        desk(-1.929, 1.793, 0, 2.046, "course", False)
        bench(-1.774, -1.797, 2.525, pi, blue)
        plant(room_frame, -2.93, -0.976, 0.044, 0.204)

    elif number == 9:
        for i in range(4):
            rack(-2.538, (i - 1.5) * 0.989, pi / 2, teal)
        for s in (-1, 1):
            for i in range(2):
                rack(1.482 + i * 1.094, s * 1.527, pi if s < 0 else 0, cold)
        for side in (-1, 1):
            u = -3.087 + side * 0.039
            room_frame.pipe(
                [
                    (u, -1.736, 0.12),
                    (u, -1.736, 1.89),
                    (u, -1.591, 2.17),
                    (u, 1.69, 2.17),
                    (u, 1.831, 1.973),
                    (u, 1.831, 0.11),
                ],
                0.055,
                brass if side == 1 else black,
            )
        for i in range(3):
            B(-1.354, (i - 1) * 1.206, 0.237, 0.658, 0.952, 0.377, blue, cut=0.069)
            for j in range(4):
                B(-1.354, (i - 1) * 1.206 + (j - 1.5) * 0.215, 0.447, 0.537, 0.102, 0.085, plate)

    elif number == 11:
        kitchen = Mount(0, 1.734)
        counter(kitchen, 6.04, 0.817, 0.87, plate, 7)
        # Hood, flue, ceramic range and two different pots.
        B(-1.722, 2.061, 1.821, 0.621, 0.259, 0.742, iron, cut=0.056)
        B(-1.722, 1.796, 1.913, 1.914, 0.63, 0.194, heavy, 0.034, cut=0.12)
        for i in range(7):
            B(-2.36 + i * 0.215, 1.47, 1.93, 0.154, 0.035, 0.092, coal)
        B(-1.719, 1.749, 0.924, 1.818, 0.721, 0.077, black, 0.016)
        for u, r, h in ((-2.077, 0.264, 0.33), (-1.307, 0.224, 0.182)):
            C(u, 1.726, 0.981, r + 0.036, 0.042, coil, sides=12)
            room_frame.lathe(
                (u, 1.726, 0.991),
                Z,
                [(0, r * 0.77), (0.056, r), (h, r), (h + 0.018, r * 1.05)],
                brass if h > 0.3 else foil,
            )
            C(u, 1.726, 1.041 + h, r, 0.046, rib, sides=12, end=r * 0.593)
            C(u, 1.726, 1.102 + h, 0.059, 0.092, black, sides=8)
            for s in (-1, 1):
                B(u + s * r * 1.063, 1.726, 0.993 + h * 0.72, 0.148, 0.101, 0.052, cord)
        # Recessed basin and bent tap.
        B(1.488, 1.743, 0.922, 1.252, 0.697, 0.075, rib, cut=0.088)
        B(1.488, 1.743, 0.962, 1.105, 0.543, 0.019, coal, cut=0.114)
        B(1.488, 1.743, 0.973, 0.965, 0.429, 0.012, blue, cut=0.114)
        room_frame.pipe(
            [
                (1.488, 2.016, 0.949),
                (1.488, 2.016, 1.306),
                (1.488, 1.924, 1.393),
                (1.488, 1.721, 1.393),
                (1.488, 1.721, 1.288),
            ],
            0.037,
            foil,
            8,
        )
        for j in range(2):
            B(1.554, 1.982, 1.387 + j * 0.443, 2.768, 0.355, 0.058, timber)
            for i in range(7):
                C(
                    0.473 + i * 0.353,
                    1.936,
                    1.543 + j * 0.443,
                    0.111,
                    0.251,
                    (cup, brass, blue, foil)[(i + j) % 4],
                    sides=8,
                )
                C(0.473 + i * 0.353, 1.936, 1.674 + j * 0.443, 0.116, 0.036, cord, sides=8)
        island = Mount(-0.13, -1.392)
        counter(island, 3.456, 1.032, 0.827, timber, 4)
        island.b(-0.594, 0.037, 0.875, 1.129, 0.701, 0.068, wood, cut=0.065)
        for i in range(5):
            island.oval(
                -0.931 + i * 0.122,
                -0.097 + 0.048 * (i % 2),
                0.987,
                0.111,
                0.095,
                0.079,
                red if i % 2 else greens[1],
                6,
            )
        island.b(-0.53, 0.241, 0.936, 0.482, 0.094, 0.037, foil, turn=0.073)
        island.b(-0.164, 0.268, 0.939, 0.243, 0.077, 0.065, black, turn=0.073)
        flask(island, 1.214, 0.277, 0.849, 0.093, brass)
        flask(island, 1.431, 0.22, 0.849, 0.101, blue)
        for j in range(4):
            C(0.531, -1.454, 0.865 + j * 0.039, 0.273, 0.04, cup)
        parcel(2.516, -1.412, 0.074, 0.853, 0.927, 0.724, timber)
        plant(room_frame, 2.538, -1.412, 0.858, 0.208)
        seat(-2.536, -1.388, 0)

    elif number == 12:
        # Long mess table, shared food and place settings.
        bench(0.095, 1.86, 4.669, 0, clay)
        a = Mount(0.071, 1.158)
        counter(a, 4.23, 0.796, 0.798, wood)
        for i in range(4):
            u = -1.536 + i * 1.011
            a.c(u, 0.069, 0.848, 0.223, 0.064, cup, sides=10)
            a.c(u, 0.069, 0.879, 0.173, 0.018, timber)
            a.c(u, 0.069, 0.902, 0.145, 0.036, paint if i % 2 else greens[2], sides=8)
            mug_at(a, u + 0.334, 0.11, 0.822)
            for s in (-1, 1):
                a.b(u + 0.281 * s, 0.034, 0.847, 0.027, 0.251, 0.032, foil)
        a.c(-0.039, -0.105, 0.852, 0.186, 0.081, brass)
        for q in range(5):
            a.oval(
                -0.047 + 0.103 * cos(1.32 * q),
                -0.114 + 0.112 * sin(1.32 * q),
                0.942 + q * 0.019,
                0.081,
                0.086,
                0.082,
                greens[q] if q % 2 else red,
                6,
            )
        plant(room_frame, -2.779, 1.426, 0.048, 0.256)
        plant(room_frame, 2.89, 1.567, 0.044, 0.213)
        for s in (-1, 1):
            t = Mount(s * 1.827, -1.464)
            counter(t, 1.014, 0.811, 0.721, wood)
            seat(1.042 * s, -1.503, -s * pi / 2)
            seat(2.668 * s, -1.505, s * pi / 2)
            mug_at(t, 0.31, 0.129, 0.738)
            mug_at(t, -0.277, -0.149, 0.738)
            t.b(0.036, 0.014, 0.761, 0.309, 0.455, 0.028, linen, turn=0.133 * s)
            t.b(-0.011, 0.046, 0.783, 0.119, 0.249, 0.016, leather, turn=0.072 * s)
        # A pinned photo rail above the banquette.
        B(0, 2.071, 1.61, 3.539, 0.112, 0.687, timber, 0.021)
        for j in range(5):
            u = (j - 2) * 0.666
            B(u, 1.997, 1.622, 0.554, 0.058, 0.474, cup)
            B(u, 1.96, 1.635, 0.472, 0.027, 0.341, blue if j % 2 else port)
            C(u - 0.074, 1.937, 1.681, 0.089, 0.03, paint if j % 2 else cold, Y, 8)

    elif number == 14:
        # Sterile specimen chest and illuminated nutrient chambers.
        bench_a = Mount(-1.939, 1.671)
        counter(bench_a, 2.382, 0.893, 0.804, foil, 3)
        for i in range(3):
            u = -2.675 + i * 0.721
            C(u, 1.664, 0.901, 0.302, 0.154, iron)
            C(u, 1.664, 0.992, 0.273, 0.063, teal)
            plant(room_frame, u, 1.664, 1.015, 0.181)
            C(u, 1.664, 1.928, 0.303, 0.146, plate)
            C(u, 1.664, 1.999, 0.268, 0.021, iron, sides=24)
            C(u, 1.664, 2.019, 0.167, 0.026, foil, sides=24)
            C(u, 1.664, 2.036, 0.089, 0.011, sea, sides=24)
            for q in range(6):
                angle = q * tau / 6
                C(u + 0.226 * cos(angle), 1.664 + 0.226 * sin(angle), 2.014, 0.013, 0.014, brass, sides=6)
            C(u, 1.664, 1.846, 0.264, 0.035, leaflight)
            for k in range(3):
                t = k * tau / 3 + 0.346
                C(u + 0.277 * cos(t), 1.664 + 0.277 * sin(t), 1.438, 0.023, 0.929, rib, sides=6)
        # Microscope and test-tube rack in contrasting scales.
        t = Mount(1.978, 1.539)
        counter(t, 2.24, 1.055, 0.816, cup, 2)
        t.b(-0.391, 0, 0.912, 0.716, 0.577, 0.138, blue, 0.035)
        t.pipe(
            [(-0.175, 0.17, 0.963), (-0.175, 0.17, 1.519), (-0.28, 0.028, 1.621), (-0.452, -0.083, 1.621)],
            0.073,
            foil,
            8,
        )
        t.c(-0.462, -0.077, 1.526, 0.097, 0.315, coal)
        t.c(-0.462, -0.077, 1.37, 0.057, 0.127, brass)
        t.c(-0.462, -0.077, 1.451, 0.106, 0.028, foil, sides=20)
        t.c(-0.462, -0.077, 1.609, 0.102, 0.021, plate, sides=20)
        # Rack focus, lens retainer, mechanical stage and a slide.
        t.c(-0.175, 0.078, 1.349, 0.086, 0.11, heavy, Y, 20)
        t.c(-0.175, 0.013, 1.349, 0.059, 0.027, brass, Y, 20)
        t.c(-0.175, -0.006, 1.349, 0.036, 0.019, black, Y, 16)
        t.b(-0.248, 0.064, 1.144, 0.204, 0.154, 0.055, iron, 0.008)
        t.b(-0.456, -0.073, 1.226, 0.268, 0.117, 0.013, port, 0.002)
        t.b(-0.441, -0.072, 1.153, 0.406, 0.331, 0.045, iron)
        t.c(-0.449, -0.069, 1.196, 0.107, 0.04, cold)
        t.pipe([(-0.467, -0.081, 1.612), (-0.612, -0.232, 1.76)], 0.079, black)
        for h in (0.902, 1.119):
            t.b(0.542, -0.051, h, 0.701, 0.481, 0.043, plate, cut=0.055)
        for i in range(4):
            for j in range(2):
                q = 0.293 + i * 0.169
                k = -0.164 + j * 0.228
                t.c(q, k, 1.142, 0.062, 0.433, (cold, teal, sea, greens[2])[i], sides=14)
                t.c(q, k, 1.321, 0.064, 0.026, brass, sides=14)
                t.c(q, k, 1.374, 0.067, 0.059, cup, sides=14)
                t.c(q, k, 1.405, 0.049, 0.006, blue, sides=14)
        for sign in (-1, 1):
            t.c(0.542 + 0.331 * sign, -0.059, 0.973, 0.018, 0.305, foil, sides=10)
        desk(-1.853, -1.76, pi, 2.245, "wave", False)
        # The lower connection to the observation deck is offset to starboard.
        a = Mount(end - 0.529, -1.538, -pi / 2)
        counter(a, 1.46, 0.769, 0.858, plate, 2)
        for i in range(4):
            flask(a, -0.536 + i * 0.34, 0.129, 0.876, 0.12, sea if i % 2 else cup)
        a.chart(0, 0.224, 1.553, 1.561, 0.858, "wave")

    elif number == 15:
        # Articulated examination couches, raised headrest and side rails.
        def couch(u, v):
            a = Mount(u, v)
            a.b(0, 0, 0.194, 1.337, 0.632, 0.284, heavy, 0.045)
            a.b(0, 0, 0.466, 0.817, 0.485, 0.335, plate, cut=0.069)
            a.b(0, 0, 0.643, 2.164, 0.945, 0.135, foil, 0.047)
            a.pad(0.211, 0, 0.759, 1.656, 0.872, 0.191, cup)
            a.bar((-1.009, 0, 1.051), (-0.56, 0, 0.763), 0.885, 0.178, cup)
            a.pad(-0.846, 0, 1.05, 0.361, 0.709, 0.129, pillow)
            a.b(0.473, 0, 0.869, 0.713, 0.887, 0.065, blue, 0.016)
            for s in (-1, 1):
                a.pipe(
                    [
                        (-0.527, s * 0.47, 0.677),
                        (-0.527, s * 0.47, 0.971),
                        (0.585, s * 0.47, 0.971),
                        (0.585, s * 0.47, 0.683),
                    ],
                    0.027,
                    foil,
                )
            a.b(0.928, 0, 0.873, 0.082, 0.648, 0.112, plate, cut=0.021)

        couch(-1.573, 1.309)
        couch(1.829, -1.355)
        a = Mount(-2.967, 1.288)
        a.c(0, 0, 0.117, 0.184, 0.127, iron)
        a.c(0, 0, 0.985, 0.029, 1.831, foil, sides=6)
        a.pipe([(0, 0, 1.764), (0.152, 0, 1.898), (0.372, 0, 1.898)], 0.024, plate)
        a.b(0.29, 0, 1.652, 0.179, 0.089, 0.381, cold, 0.025)
        a.pipe([(0.291, 0, 1.46), (0.373, 0, 1.221), (0.524, 0, 1.061)], 0.013, sea)
        med = Mount(1.966, 1.776)
        counter(med, 2.297, 0.714, 0.869, foil, 3)
        med.chart(-0.428, 0.133, 1.466, 1.25, 0.846, "wave")
        med.b(0.679, 0.148, 1.491, 0.714, 0.292, 0.932, cup, 0.038)
        med.b(0.679, -0.009, 1.492, 0.512, 0.062, 0.151, blue)
        med.b(0.679, -0.022, 1.492, 0.158, 0.066, 0.551, blue)
        controls(med, -0.518, -0.158, 0.912, 0.826)
        for u in (0.319, 0.694, 0.956):
            flask(med, u, -0.171, 0.897, 0.069, blue, foil)
        # Surgical light on a real jointed boom.
        room_frame.pipe(
            [
                (-0.542, 2.046, 1.219),
                (-0.542, 2.046, 1.865),
                (-0.876, 1.696, 2.054),
                (-1.429, 1.212, 2.054),
            ],
            0.051,
            foil,
        )
        C(-1.429, 1.212, 1.961, 0.303, 0.174, plate, sides=12, end=0.216)
        C(-1.429, 1.212, 1.87, 0.243, 0.043, teal)
        parcel(-2.33, -1.513, 0.073, 1.437, 0.899, 0.611, cup)
        B(-2.33, -1.51, 0.727, 0.461, 0.146, 0.038, blue)
        B(-2.33, -1.51, 0.729, 0.149, 0.442, 0.039, blue)
        seat(-1.125, -1.402, 0)

    elif number == 16:
        # Six sealed berths. The stepped longitudinal glass shell follows
        # the outline of the cradle instead of intersecting a second cylinder.
        for sign in (-1, 1):
            for j in range(3):
                u = (j - 1) * 2.026
                a = Mount(u, sign * 1.394, pi if sign < 0 else 0)
                a.b(0, 0, 0.288, 1.837, 1.066, 0.49, heavy, 0.049, cut=0.17)
                a.b(0, -0.543, 0.271, 1.301, 0.072, 0.202, coal, cut=0.034)
                a.b(0, -0.589, 0.284, 0.93, 0.023, 0.039, teal if j != 1 else cold)
                a.lathe(
                    (0, 0, 0.666),
                    X,
                    [
                        (-0.914, 0.287),
                        (-0.781, 0.492),
                        (-0.628, 0.511),
                        (0.63, 0.511),
                        (0.79, 0.488),
                        (0.921, 0.281),
                    ],
                    blue,
                    32,
                )
                a.lathe(
                    (0, 0, 0.672),
                    X,
                    [(-0.662, 0.519), (-0.599, 0.531), (0.612, 0.531), (0.661, 0.519)],
                    cold if (sign, j) != (1, 1) else sea,
                    32,
                    False,
                )
                for k in (-0.726, 0, 0.726):
                    a.rim((k, 0, 0.675), X, 0.559, 0.077, 0.092 if not k else 0.127, heavy, 28)
                    a.rim((k - 0.041, 0, 0.676), X, 0.565, 0.016, 0.027, foil, 28)
                    for v in (-0.995, 0.154, 0.907):
                        axis = (0, sin(v), cos(v))
                        a.c(k + 0.016, 0.56 * axis[1], 0.675 + 0.56 * axis[2], 0.016, 0.015, brass, axis, 6)
                for s in (-1, 1):
                    a.b(0, s * 0.485, 0.885, 1.53, 0.069, 0.079, iron, cut=0.021)
                    a.c(s * 0.896, 0, 0.669, 0.362, 0.065, plate, X, 18)
                    a.c(s * 0.933, 0, 0.669, 0.229, 0.041, black, X, 18)
                    a.c(s * 0.956, 0, 0.669, 0.139, 0.012, teal, X, 18)
                a.b(-0.274, -0.502, 0.838, 0.351, 0.079, 0.199, coal, cut=0.025)
                a.b(0.277, -0.515, 0.835, 0.223, 0.068, 0.099, heavy, cut=0.015)
                a.b(0.277, -0.551, 0.835, 0.164, 0.009, 0.052, cup, cut=0.004)
                for n in range(8):
                    a.b(0.225 + 0.015 * n, -0.557, 0.835, 0.009 if n % 2 else 0.004, 0.005, 0.037, black)
                for k in (-0.529, 0.529):
                    a.b(k, -0.499, 0.881, 0.126, 0.087, 0.12, iron, 0.011)
                    a.b(k, -0.548, 0.877, 0.063, 0.021, 0.091, brass, 0.005)
                for k in range(3):
                    a.b(-0.359 + 0.081 * k, -0.547, 0.842, 0.053, 0.019, 0.064, teal if k != 1 else amber)
                a.b(-0.34, 0, 1.211, 0.382, 0.144, 0.029, teal if sign > 0 else sea)
        room_frame.chart(0, back, 1.704, 1.878, 0.645, "wave")
        for u in (-2.711, -2.378, 2.378, 2.711):
            C(u, 1.986, 1.639, 0.081, 0.874, foil, sides=14)
            C(u, 1.986, 1.577, 0.094, 0.218, cold, sides=14)

    elif number == 18:
        # Stator, copper windings and magnetic collars, on a sunken plinth.
        u, v = -1.937, 0.054
        B(u, v, 0.156, 2.04, 2.839, 0.226, heavy, 0.043, cut=0.244)
        for h, r, height, m in [
            (0.391, 0.947, 0.284, iron),
            (0.565, 0.867, 0.067, brass),
            (1.108, 0.658, 1.042, coil),
            (1.699, 0.913, 0.223, plate),
            (1.856, 0.831, 0.096, coal),
            (1.983, 0.616, 0.151, brass),
            (2.062, 0.476, 0.064, black),
            (2.111, 0.292, 0.056, amber),
        ]:
            C(u, v, h, r, height, m, sides=16)
        for j in range(7):
            C(u, v, 0.687 + j * 0.136, 0.68, 0.063, brass, sides=16)
        for i in range(12):
            k = i * pi / 6
            xx = u + 0.769 * cos(k)
            yy = v + 0.769 * sin(k)
            B(xx, yy, 1.063, 0.125, 0.125, 1.108, iron, cut=0.02, turn=k)
            C(xx, yy, 1.818, 0.063, 0.037, brass, sides=6)
            B(xx, yy, 1.061, 0.174, 0.157, 0.109, heavy, turn=k)
        for s in (-1, 1):
            room_frame.pipe(
                [
                    (u + 0.46 * s, v + 0.615, 1.569),
                    (u + 0.593 * s, v + 1.219, 1.794),
                    (u + 0.769 * s, v + 1.475, 1.794),
                    (u + 0.769 * s, v + 1.868, 1.794),
                ],
                0.108,
                rib,
                9,
            )
            room_frame.pipe(
                [
                    (u + s * 0.514, -0.621, 0.694),
                    (u + s * 0.672, -1.285, 0.718),
                    (u + s * 0.672, -1.417, 0.594),
                    (u + s * 0.672, -1.417, 0.166),
                ],
                0.123,
                brass,
                9,
            )
        # Three separate bus couplers, with service valves facing the aisle.
        B(2.702, 0.051, 0.118, 0.951, 3.951, 0.153, heavy, cut=0.112)
        for j in range(3):
            k = 1.262 * (j - 1)
            room_frame.lathe(
                (2.723, k, 0.192),
                Z,
                [(0, 0.429), (0.127, 0.441), (0.219, 0.357), (1.327, 0.357), (1.463, 0.405), (1.67, 0.263)],
                blue,
                12,
            )
            for h in [0.551, 1.326, 1.584]:
                C(2.723, k, h, 0.387, 0.102, plate)
            C(2.723, k, 1.973, 0.163, 0.267, coal)
            C(2.723, k, 2.065, 0.211, 0.076, coil)
            room_frame.pipe(
                [(2.723, k, 0.816), (2.037, k, 0.816), (1.881, k, 0.656), (1.881, k, 0.137)], 0.093, brass
            )
            C(1.822, k, 0.818, 0.178, 0.288, paint, X)
            C(1.64, k, 0.818, 0.124, 0.054, glass, X)
            C(1.61, k, 0.818, 0.056, 0.028, teal, X)
        for z, mat in ((0.28, plate), (0.48, brass)):
            room_frame.pipe([(1.086, -1.831, z), (1.086, 1.991, z)], 0.063, mat)
            for q in (-1, 1):
                B(1.086, 1.731 * q, z, 0.206, 0.094, 0.187, heavy)
        B(-1.859, -1.748, 0.447, 1.433, 0.568, 0.812, coal, 0.046)
        controls(Mount(-1.859, -1.756), 0, 0, 0.877, 1.231)
        wheel(-1.849, -2.067, 0.469, 0.217, red)

    elif number == 19:
        # Tools hang from individual catches. Keep the centres and approach
        # clearances of the workshop bench and its two-joint service arm.
        a = Mount(-1.94, 1.662)
        counter(a, 2.377, 0.861, 0.864, wood, 3)
        a.b(0, 0.426, 1.52, 2.381, 0.076, 1.028, coal, cut=0.081)
        for z in (1.064, 1.967):
            a.b(0, 0.382, z, 2.207, 0.021, 0.023, iron)
            for u in (-1.062, 0, 1.062):
                a.c(u, 0.365, z, 0.019, 0.017, brass, Y, 6)
        for i in range(7):
            u = (i - 3) * 0.298
            finish = leather if i % 2 else paint
            a.b(u, 0.382, 1.152, 0.098, 0.025, 0.08, heavy, 0.007)
            a.b(u, 0.361, 1.178, 0.074, 0.033, 0.014, brass)
            a.b(u, 0.339, 1.527, 0.112, 0.092, 0.066, heavy, 0.008)
            a.b(u, 0.286, 1.527, 0.089, 0.019, 0.031, brass, 0.005)
            a.lathe(
                (u, 0.333, 1.161),
                Z,
                [
                    (0, 0.027),
                    (0.013, 0.042),
                    (0.043, 0.044),
                    (0.193, 0.033),
                    (0.263, 0.036),
                    (0.274, 0.042),
                    (0.284, 0.032),
                ],
                finish,
            )
            for z in (1.208, 1.24, 1.274):
                a.c(u, 0.333, z, 0.044, 0.007, coal, sides=12)
            a.c(u, 0.333, 1.448, 0.04, 0.029, foil, sides=12)
            if i in (0, 5):
                # Cross peen and a polished striking face.
                a.c(u, 0.333, 1.578, 0.022, 0.246, rib, sides=12)
                a.b(u, 0.333, 1.714, 0.18, 0.083, 0.079, iron, 0.011)
                a.c(u - 0.088, 0.333, 1.714, 0.048, 0.035, foil, X, 14)
                a.b(u + 0.109, 0.333, 1.714, 0.049, 0.079, 0.037, rib, 0.006)
            elif i in (1, 3, 6):
                r = {1: 0.088, 3: 0.102, 6: 0.077}[i]
                a.b(u, 0.333, 1.559, 0.041, 0.031, 0.217, rib, 0.004)
                a.rim((u, 0.333, 1.731), Y, r, 0.031, 0.038, foil, 18)
                a.rim((u, 0.314, 1.731), Y, r - 0.018, 0.012, 0.009, iron, 12)
            else:
                a.c(u, 0.333, 1.626, 0.014, 0.343, foil, sides=10)
                a.c(u, 0.333, 1.804, 0.018, 0.048, iron, sides=6)
                a.b(u, 0.333, 1.838, 0.037, 0.014, 0.041, rib, 0.003)
        # Cast vice with a steel slide, knurled screw and stop collars.
        a.lathe(
            (0.484, -0.124, 0.87),
            Z,
            [
                (0, 0.223),
                (0.017, 0.239),
                (0.044, 0.236),
                (0.054, 0.2),
                (0.115, 0.187),
                (0.14, 0.211),
                (0.153, 0.201),
            ],
            blue,
            24,
        )
        a.rim((0.484, -0.124, 0.936), Z, 0.212, 0.024, 0.017, brass, 24)
        a.b(0.484, -0.124, 1.053, 0.547, 0.279, 0.108, iron, 0.014, cut=0.031)
        a.b(0.479, -0.124, 1.109, 0.433, 0.18, 0.044, foil, 0.007)
        for k in (-1, 1):
            u = 0.467 + k * 0.167
            a.b(u, -0.124, 1.173, 0.113, 0.288, 0.191, heavy, 0.019)
            a.b(u, -0.124, 1.257, 0.125, 0.325, 0.063, rib, 0.008)
            a.b(u - k * 0.064, -0.124, 1.249, 0.017, 0.309, 0.066, foil, 0.003)
            for t in range(8):
                a.b(u - k * 0.035, -0.25 + 0.036 * t, 1.289, 0.041, 0.006, 0.003, iron)
            a.c(u, -0.271, 1.152, 0.023, 0.023, brass, Y, 6)
        a.c(0.871, -0.124, 1.053, 0.029, 0.381, foil, X, 12)
        for j in range(8):
            a.c(0.781 + j * 0.024, -0.124, 1.053, 0.036, 0.01, rib, X, 12)
        a.c(1.035, -0.124, 1.053, 0.054, 0.082, brass, X, 16)
        a.c(1.054, -0.124, 1.069, 0.015, 0.316, foil, Z, 12)
        for z in (0.914, 1.224):
            a.c(1.054, -0.124, z, 0.031, 0.037, heavy, sides=12)
        for i in range(3):
            z = 0.914 + i * 0.071
            a.lathe(
                (-0.525, 0.059, z),
                Z,
                [
                    (-0.036, 0.278),
                    (-0.028, 0.29),
                    (0.028, 0.29),
                    (0.036, 0.278),
                    (0.036, 0.197),
                    (0.022, 0.184),
                    (-0.036, 0.184),
                    (-0.036, 0.278),
                ],
                brass if i == 1 else rib,
                24,
                False,
            )
        for j in range(8):
            theta = tau * j / 8
            a.c(-0.525 + 0.239 * cos(theta), 0.059 + 0.239 * sin(theta), 1.093, 0.022, 0.004, coal, sides=8)
        # Separate bearings, hydraulic rams, hose clamps and an amber service perimeter.
        B(2.012, 0.061, 0.243, 2.24, 2.117, 0.387, coal, 0.057, cut=0.24)
        B(2.012, 0.061, 0.462, 2.09, 1.994, 0.078, iron, 0.016, cut=0.225)
        for k in (-1, 1):
            B(2.012, 0.061 + k * 0.905, 0.504, 1.514, 0.058, 0.01, heavy)
            for i in range(11):
                B(2.012 + (i - 5) * 0.132, 0.061 + k * 0.905, 0.511, 0.059, 0.056, 0.006, paint, turn=0.31)
            for t in (-1, 1):
                C(2.012 + k * 0.951, 0.061 + t * 0.697, 0.511, 0.035, 0.027, brass, sides=6)
        C(2.575, 0.414, 0.631, 0.411, 0.293, heavy, sides=24)
        for z, r, h, m in [
            (0.56, 0.424, 0.032, iron),
            (0.706, 0.42, 0.041, paint),
            (0.784, 0.339, 0.033, brass),
        ]:
            C(2.575, 0.414, z, r, h, m, sides=24)
        joints = [(2.575, 0.414, 0.819), (2.53, 0.65, 1.843), (1.462, 0.066, 1.742), (1.467, -0.248, 1.311)]
        for a, b in zip(joints, joints[1:]):
            room_frame.bar(a, b, 0.226, 0.244, paint)
            start, end = V(a), V(b)
            offset = V((0.071, 0.151, 0))
            room_frame.pipe([start + offset, end + offset], 0.043, cord)
            step = end - start
            pivot = V((0, -0.107, 0))
            for t in (0.22, 0.76):
                room_frame.bar(start + step * t, start + step * t + pivot * 1.37, 0.083, 0.093, iron)
            rod_start = room_frame.p(*(start + pivot + step * 0.145))
            rod_end = room_frame.p(*(start + pivot + step * 0.834))
            rod(rod_start, rod_end, 0.025, foil, 14)
            rod(rod_start, V(rod_start).lerp(V(rod_end), 0.51), 0.046, heavy, 16)
        for a in joints:
            C(*a, 0.164, 0.322, heavy, Y, 18)
            C(a[0], a[1] - 0.164, a[2], 0.136, 0.017, rib, Y, 18)
            C(a[0], a[1] - 0.183, a[2], 0.083, 0.035, brass, Y, 16)
            C(a[0], a[1] - 0.204, a[2], 0.04, 0.013, iron, Y, 6)
            for j in range(6):
                t = j * pi / 3
                C(a[0] + 0.111 * cos(t), a[1] - 0.179, a[2] + 0.111 * sin(t), 0.012, 0.016, foil, Y, 6)
        for s in (-1, 1):
            room_frame.bar(joints[-1], (1.466 + s * 0.235, -0.248, 1.168), 0.081, 0.087, rib)
            B(1.466 + s * 0.228, -0.248, 1.064, 0.063, 0.131, 0.209, heavy, 0.011)
            C(1.466 + s * 0.223, -0.32, 1.146, 0.022, 0.021, brass, Y, 8)
        C(1.466, -0.248, 0.663, 0.371, 0.325, black, sides=28)
        C(1.466, -0.248, 0.894, 0.237, 0.159, brass, sides=24)
        C(1.466, -0.248, 0.98, 0.137, 0.022, iron, sides=18)
        room_frame.rim((1.466, -0.248, 0.994), Z, 0.092, 0.023, 0.017, foil, 20)
        for i in range(12):
            t = i * pi / 6
            B(1.466 + 0.37 * cos(t), -0.248 + 0.37 * sin(t), 0.736, 0.136, 0.068, 0.23, rib, 0.006, turn=t)
        parcel(-2.26, -1.316, 0.063, 1.432, 0.97, 0.451, blue)
        for i in range(3):
            row = -1.576 + 0.259 * i
            room_frame.rim((-2.26, row, 0.686), X, 0.121, 0.018, 1.127, foil, 18)
            for sign in (-1, 1):
                room_frame.rim((-2.26 + sign * 0.451, row, 0.686), X, 0.127, 0.008, 0.045, brass, 18)
        for sign in (-1, 1):
            B(-2.26 + sign * 0.451, -1.316, 0.546, 0.124, 0.83, 0.032, heavy, 0.004)
        seat(-1.471, 0.673, 0)
        carrier(1.986, -1.495, -0.326)
        trolley = Mount(1.986, -1.495, -0.326)
        for sign in (-1, 1):
            trolley.c(sign * 0.208, 0.441, 1.054, 0.054, 0.192, cord, X, 12)
            trolley.c(sign * 0.294, 0.441, 1.054, 0.056, 0.014, brass, X, 12)
            trolley.c(sign * 0.049, 0.341, 0.957, 0.017, 0.014, red if sign < 0 else teal, Y, 8)
            trolley.b(sign * 0.316, -0.119, 0.341, 0.064, 0.017, 0.102, iron, 0.005)
            trolley.b(sign * 0.316, -0.132, 0.341, 0.024, 0.012, 0.079, cold)

    elif number == 20:
        # Wood slats below each load, colour-coded cinches and varied stacks.
        def load(u, v, rows, turn=0):
            a = Mount(u, v, turn)
            for i in range(5):
                a.b((i - 2) * 0.244, 0, 0.142, 0.209, 1.029, 0.072, timber)
            for s in (-1, 1):
                a.b(0, s * 0.359, 0.078, 1.186, 0.104, 0.083, iron)
            for i in range(rows):
                parcel(
                    u, v, 0.212 + i * 0.625, 1.104, 0.932, 0.559, (plate, wood, blue)[(rows + i) % 3], turn
                )

        for i, (u, v, n) in enumerate(
            [
                (-2.464, 1.572, 3),
                (-1.218, 1.52, 2),
                (1.396, 1.587, 3),
                (2.617, 1.542, 3),
                (-2.497, 0.291, 2),
                (-2.21, -1.376, 1),
                (2.504, -1.439, 1),
            ]
        ):
            load(u, v, n, -0.051 if i == 5 else 0)
        carrier(-0.221, -1.336, pi / 2)
        for q in range(2):
            u = 1.006 + q * 0.485
            C(u, -1.538, 0.549, 0.223, 0.961, blue, sides=10)
            for z in (0.157, 0.489, 0.978):
                C(u, -1.538, z, 0.241, 0.055, brass)
            C(u, -1.538, 1.052, 0.064, 0.046, iron)

    elif number == 21:
        # A pair of walk-in chiller doors, with exposed chilled-water lines.
        for i in range(3):
            u = -2.456 + i * 1.303
            B(u, 1.599, 1.096, 1.266, 1.023, 2.084, foil, 0.049, cut=0.079)
            B(u, 1.059, 1.128, 1.147, 0.121, 1.818, heavy, cut=0.061)
            B(u, 0.974, 1.112, 1.056, 0.081, 1.706, blue, cut=0.038)
            B(u, 0.923, 1.421, 0.741, 0.052, 0.719, glass, cut=0.048)
            for k in range(3):
                B(u, 0.888, 1.196 + 0.209 * k, 0.668, 0.032, 0.067, sea if k != 1 else cold)
            B(u, 0.91, 1.932, 0.448, 0.049, 0.051, teal)
            room_frame.pipe(
                [
                    (u - 0.427, 0.91, 1.417),
                    (u - 0.427, 0.834, 1.363),
                    (u - 0.427, 0.834, 0.739),
                    (u - 0.427, 0.91, 0.701),
                ],
                0.031,
                rib,
            )
            for k in range(3):
                B(u, 0.922, 0.396 + 0.068 * k, 0.687, 0.046, 0.039, cord)
        for i in range(2):
            u = 2.106 + i * 0.418
            room_frame.pipe(
                [(u, 2.014, 0.23), (u, 2.014, 1.877), (u - 0.142, 2.014, 2.025), (1.068, 2.014, 2.025)],
                0.083,
                brass if i else iron,
            )
            wheel(u, 1.802, 1.314, 0.17, blue if i else paint)
        # Open bins of citrus and greens opposite the doors.
        for s in (-1, 1):
            u = s * 1.907
            counter(Mount(u, -1.467), 2.17, 1.013, 0.64, wood, 3)
            for j in range(2):
                ux = u + (j - 0.5) * 0.987
                B(ux, -1.467, 0.687, 0.929, 0.838, 0.064, coal)
                for k in (-1, 1):
                    B(ux + k * 0.456, -1.467, 0.814, 0.046, 0.856, 0.285, wood)
                    B(ux, -1.467 + k * 0.395, 0.813, 0.912, 0.041, 0.212, timber)
                for i in range(8):
                    pos = i % 3
                    room_frame.oval(
                        ux + (pos - 1) * 0.257,
                        -1.467 + (i // 3 - 1) * 0.241,
                        0.891 + 0.046 * (i % 2),
                        0.138,
                        0.133,
                        0.138,
                        (paint, red, greens[1], greens[2])[(j * 2 + i % 2 + 1 + s) % 4],
                        5,
                    )
        rack(2.842, 0.227, -pi / 2, cold)

    elif number == 22:
        # Three sealed EVA suits. The cradles have shoulder yokes, shin stops
        # and an independent breather pack behind each suit.
        def suit(u):
            a = Mount(u, 1.682)
            a.b(0, 0.208, 1.037, 1.021, 0.338, 1.975, coal, cut=0.081)
            a.b(0, 0.206, 2.023, 1.061, 0.452, 0.083, plate, cut=0.034)
            a.b(0, 0.015, 0.136, 0.951, 0.695, 0.171, iron, cut=0.075)
            a.b(0, 0.037, 1.064, 0.49, 0.38, 0.72, blue, 0.041)
            a.b(0, -0.147, 1.097, 0.474, 0.334, 0.582, cup, 0.063)
            a.b(0, -0.326, 1.123, 0.306, 0.078, 0.239, iron, cut=0.021)
            a.b(0, -0.381, 1.166, 0.214, 0.034, 0.052, teal)
            a.b(0, -0.137, 0.869, 0.48, 0.359, 0.098, brass)
            for s in (-1, 1):
                a.c(s * 0.133, -0.111, 0.556, 0.111, 0.519, linen, sides=7)
                a.c(s * 0.133, -0.111, 0.514, 0.127, 0.063, heavy, sides=7)
                a.b(s * 0.133, -0.172, 0.283, 0.231, 0.354, 0.178, coal, cut=0.046)
                a.pipe(
                    [(s * 0.211, -0.087, 1.299), (s * 0.342, -0.133, 1.061), (s * 0.371, -0.251, 0.832)],
                    0.102,
                    cup,
                    7,
                )
                a.c(s * 0.364, -0.217, 0.887, 0.109, 0.086, paint, sides=7)
                a.oval(s * 0.37, -0.253, 0.771, 0.084, 0.081, 0.126, cord, 6)
                a.c(s * 0.194, 0.063, 1.348, 0.089, 0.764, plate, sides=7)
            a.c(0, -0.11, 1.415, 0.183, 0.111, brass, sides=10)
            a.oval(0, -0.093, 1.62, 0.246, 0.234, 0.232, cup, 20)
            a.oval(0, -0.241, 1.628, 0.229, 0.162, 0.174, glass, 20)
            for sign in (-1, 1):
                a.c(sign * 0.237, -0.134, 1.605, 0.094, 0.063, brass, X, 18)
                a.c(sign * 0.273, -0.134, 1.605, 0.062, 0.015, rib, X, 16)
                for k in range(3):
                    a.b(
                        sign * 0.106,
                        -0.228,
                        1.156 + 0.036 * k,
                        0.103,
                        0.009,
                        0.014,
                        brass if k == 2 else heavy,
                    )
            a.b(-0.047, -0.399, 1.686, 0.118, 0.024, 0.023, cold)
            a.pipe(
                [
                    (0.201, 0.039, 1.606),
                    (0.339, -0.049, 1.513),
                    (0.339, -0.378, 1.172),
                    (0.122, -0.368, 1.098),
                ],
                0.029,
                black,
            )

        for u in (-2.579, -1.423, 1.489):
            suit(u)
        for u in (2.281, 2.774):
            room_frame.lathe(
                (u, 1.625, 0.043),
                Z,
                [(0, 0.174), (0.107, 0.215), (1.264, 0.215), (1.466, 0.109), (1.496, 0.076)],
                blue,
                9,
            )
            for h in (0.259, 1.11):
                C(u, 1.625, h, 0.229, 0.081, foil)
            C(u, 1.625, 1.627, 0.051, 0.245, brass, Z, 8)
        for s in (-1, 1):
            u = s * 1.853
            parcel(u, -1.432, 0.069, 1.896, 0.901, 0.52, heavy)
            B(u, -1.429, 0.658, 1.571, 0.756, 0.118, cord, 0.021)
            C(u, -1.431, 0.771, 0.344, 0.119, brass, sides=12)
            C(u, -1.431, 0.836, 0.269, 0.051, black, sides=12)
            C(u, -1.431, 0.891, 0.146, 0.124, plate, sides=8)

    elif number == 23:
        # Freight lock. The capsule rests on two cradles with guide rollers.
        u, v = -0.772, 1.452
        B(u, v, 0.166, 3.308, 1.389, 0.246, iron, 0.047, cut=0.17)
        for side in (-1, 1):
            k = u + side * 0.972
            B(k, v, 0.412, 0.287, 1.127, 0.347, coal, cut=0.061)
            for s in (-1, 1):
                C(k, v + s * 0.466, 0.551, 0.138, 0.389, paint, X)
        room_frame.lathe(
            (u, v, 0.962),
            X,
            [
                (-1.541, 0.299),
                (-1.469, 0.481),
                (-1.092, 0.602),
                (0.782, 0.602),
                (1.086, 0.522),
                (1.506, 0.29),
            ],
            plate,
            14,
        )
        for k, r, mat in [
            (-1.46, 0.493, heavy),
            (-1.127, 0.624, brass),
            (-0.981, 0.621, coal),
            (0.596, 0.631, iron),
            (0.791, 0.621, paint),
            (1.366, 0.413, coal),
        ]:
            C(u + k, v, 0.962, r, 0.094, mat, X, 14)
        for j in range(3):
            q = u - 0.638 + j * 0.444
            C(q, v - 0.569, 1.04, 0.2, 0.113, heavy, Y, 10)
            C(q, v - 0.639, 1.04, 0.151, 0.064, sea, Y, 10)
            C(q, v - 0.676, 1.04, 0.104, 0.021, cold, Y, 10)
        C(u - 1.553, v, 0.962, 0.286, 0.066, coal, X, 10)
        C(u - 1.587, v, 0.962, 0.196, 0.046, amber, X, 10)
        # Motorised crane, hoist, control cabinet and incoming pallet.
        for k in (-2.853, 1.118):
            B(k, 1.814, 1.094, 0.174, 0.227, 2.076, paint, cut=0.029)
            B(k, 1.814, 0.191, 0.337, 0.433, 0.295, iron, cut=0.033)
        B(-0.848, 1.811, 2.082, 4.169, 0.196, 0.176, coal)
        B(-0.848, 1.698, 2.09, 4.02, 0.061, 0.068, paint)
        B(0.194, 1.526, 1.941, 0.479, 0.641, 0.291, iron, 0.029)
        C(0.177, 1.237, 1.781, 0.1, 0.276, brass, X, 8)
        parcel(-2.066, -1.43, 0.071, 1.838, 1.076, 0.819, plate)
        parcel(-2.38, -1.43, 0.932, 0.88, 0.866, 0.47, blue)
        carrier(1.856, -1.338, pi / 2)
        desk(2.249, 1.764, 0, 1.614, "course", False)

    elif number == 25:
        cabins(x, y)
    elif number == 26:
        # Observation lounge. The window is a deep porthole with an inset
        # optical field, insulated rim, retaining bolts and brass handrail.
        wall_code = 1
        side = Mount(end - 0.051, 0, -pi / 2)
        side.c(0, 0, 1.273, 1.03, 0.136, heavy, Y, 24)
        side.c(0, -0.083, 1.273, 0.953, 0.055, glass, Y, 24)
        side.rim((0, -0.131, 1.273), Y, 0.995, 0.114, 0.134, brass, 24)
        side.rim((0, -0.178, 1.273), Y, 0.887, 0.038, 0.087, foil, 24)
        for j in range(12):
            t = j * pi / 6
            side.c(0.942 * cos(t), -0.214, 1.273 + 0.942 * sin(t), 0.039, 0.034, iron, Y, 6)
        for k in range(37):
            t = 2.39996 * k
            r = 0.785 * math.sqrt((k + 1) / 37)
            side.c(
                r * cos(t),
                -0.118,
                1.273 + r * sin(t),
                0.014 + k % 4 * 0.004,
                0.016,
                cold if k % 5 else warm,
                Y,
                5,
            )
        side.c(0.237, -0.126, 1.489, 0.246, 0.039, cold, Y, 16)
        side.c(0.174, -0.157, 1.53, 0.226, 0.037, port, Y, 16)
        side.pipe(
            [
                (-1.392, -0.264, 0.069),
                (-1.392, -0.264, 0.861),
                (1.392, -0.264, 0.861),
                (1.392, -0.264, 0.069),
            ],
            0.043,
            brass,
            8,
        )
        wall_code = 3
        for u in (-1.22, 1.22):
            scope(u, 2.965, 1.396, 0.641)
            for i in range(4):
                a = i * pi / 2 + pi / 4
                B(u + 0.44 * cos(a), 3.126, 1.396 + 0.44 * sin(a), 0.096, 0.315, 0.09, coal)
        wall_code = 0
        bench(-0.036, 2.049, 1.786, 0)
        bench(0.832, 0, 1.232, pi / 2, clay)
        B(1.483, 0, 0.057, 1.856, 2.33, 0.026, clay, cut=0.097)
        for s in (-1, 1):
            B(1.483 + s * 0.821, 0, 0.074, 0.044, 2.18, 0.017, gold)
            B(1.483, 0 + s * 1.08, 0.074, 1.624, 0.034, 0.017, gold)
        C(1.771, -0.014, 0.128, 0.395, 0.08, coal)
        C(1.771, -0.014, 0.373, 0.098, 0.447, brass)
        C(1.771, -0.014, 0.614, 0.564, 0.083, timber, sides=16)
        for u in (1.515, 2.057):
            mug_at(room_frame, u, 0.047, 0.664)
        B(1.753, -0.17, 0.692, 0.285, 0.336, 0.079, blue, turn=0.25)
        bench(0.485, -2.459, 2.097, pi, blue)
        plant(room_frame, 1.364, 1.321, 0.042, 0.261)
        plant(room_frame, -1.161, -2.705, 0.042, 0.18)
        # Candle-like memorial lights on a narrow ledge.
        B(1.814, 1.863, 0.88, 1.442, 0.429, 0.132, wood, cut=0.08)
        for u in (1.383, 2.369):
            B(u, 1.924, 0.447, 0.101, 0.189, 0.815, plate)
        for i in range(6):
            u = 1.228 + i * 0.229
            C(u, 1.854, 1.028, 0.083, 0.166, brass, sides=8)
            C(u, 1.854, 1.133, 0.061, 0.117, warm, sides=8)
