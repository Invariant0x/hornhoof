# Exterior detail pass. The cabin, roof and all moving bulkheads remain
# separate. U runs along a hull segment, H is height, D points outboard.
part = "Frame"


def keel_fittings():
    satin = material("Pipe · satin stainless", "91a3ad", 0.63, 0.341, 0, True)
    nickel = material("Pipe · nickel rim", "c2cfce", 0.77, 0.263)
    bronze = material("Pipe · bronze connector", "bc7949", 0.64, 0.342)
    oxide = material("Pipe · oxide coat", "38464d", 0.53, 0.52)
    enamel = material("Pipe · identification", "57949e", 0.24, 0.39)
    for finish in (satin, nickel, bronze):
        fixture_codes[finish] = 10

    class Skin:
        def __init__(self, start, end):
            self.origin = V((*start, 0))
            direction = V((*end, 0)) - self.origin
            self.length = direction.length
            self.u = direction.normalized()
            self.normal = V((self.u.y, -self.u.x, 0))
            self.up = V(Z)

        def at(self, u, h, d):
            return self.origin + self.u * u + self.up * h + self.normal * d

        def panel(self, u, h, d, w, height, depth, finish, cut=0, bevel=0):
            # Chamfer the whole exposed face, not just the top and bottom.
            rings = [(d, 0)]
            if bevel:
                rings.append((d + depth - bevel, 0))
            rings.append((d + depth, bevel))
            group = loft(
                [
                    [
                        self.at(u + x, h + y, dist)
                        for x, y in corners(
                            w - 2 * inset, height - 2 * inset, max(0.001, cut - inset * 0.5) if cut else 0
                        )
                    ]
                    for dist, inset in rings
                ],
                finish,
            )
            if group and bevel:
                end = len(group.faces)
                group.edges.update(range(end - (8 if cut else 4), end))

        def fastener(self, u, h, d, r=0.021, finish=rib):
            pos = self.at(u, h, d)
            if not detail_density:
                cyl(*pos, r, 0.016, finish, self.normal, 6)
                return
            # Keep the original depth. A machined lip surrounds a dark
            # hex socket recessed into the head rather than pasted on top.
            lathe(
                pos,
                self.normal,
                [
                    (-0.01, r * 0.94),
                    (-0.007, r * 1.09),
                    (0.003, r),
                    (0.008, r * 0.81),
                    (0.008, r * 0.54),
                    (0.004, r * 0.48),
                ],
                finish,
                10,
            )
            cyl(*(pos + self.normal * 0.0048), r * 0.462, 0.0015, black, self.normal, 6)

        def tilt(self, origin, axis, up):
            f = Skin((0, 0), (1, 0))
            f.origin = V(origin)
            f.u = V(axis).normalized()
            f.up = V(up).normalized()
            f.normal = f.u.cross(f.up).normalized()
            return f

    def louvre(face, u, h, d, width, height, count):
        # The individual blades overhang their own dark ventilation channel.
        face.panel(u, h, d, width, height, 0.028, coal, 0.046, 0.009)
        face.panel(u, h, d + 0.026, width - 0.065, height - 0.054, 0.007, black, 0.025)
        dy = (height - 0.071) / count
        for row in range(count):
            top = h + height * 0.5 - 0.035 - dy * row
            profile = [
                (top - dy * 0.61, d + 0.079),
                (top, d + 0.049),
                (top, d + 0.028),
                (top - dy * 0.64, d + 0.059),
            ]
            loft(
                [
                    [face.at(x, z, y) for z, y in profile]
                    for x in (u - width * 0.5 + 0.046, u + width * 0.5 - 0.046)
                ],
                satin if detail_density else iron if row % 3 else heavy,
            )
            if detail_density:
                beam(
                    face.at(u - width / 2 + 0.046, top - dy * 0.61, d + 0.079),
                    face.at(u + width / 2 - 0.046, top - dy * 0.61, d + 0.079),
                    0.007,
                    0.005,
                    nickel,
                )

    def marker(face, u, h, d, width):
        face.panel(u, h, d, width, 0.092, 0.042, black, 0.019, 0.009)
        face.panel(u, h, d + 0.04, width - 0.054, 0.026, 0.009, amber)

    def trunk_lines():
        # The wall directly behind this bay has outer=False. The two pipes are
        # continuous between the terminal blocks. Even the largest couplings
        # have 54 mm of separation, with a clear lower sill beneath them.
        f = Skin((-1.741, PILOT_STARBOARD), (0.79, PILOT_STARBOARD))
        L = f.length
        f.panel(L * 0.5, -0.112, 0.15, L - 0.028, 0.721, 0.028, black, 0.042)
        f.panel(L * 0.5, -0.456, 0.166, L - 0.061, 0.04, 0.079, iron)
        for q in (0.13, L - 0.137):
            f.panel(q, -0.131, 0.151, 0.204, 0.826, 0.237, heavy, 0.045, 0.021)
            f.panel(q, -0.133, 0.38, 0.145, 0.669, 0.026, iron, 0.043, 0.009)
            for h in (-0.382, 0.134):
                f.fastener(q, h, 0.41, 0.031)
            f.panel(q, -0.128, 0.401, 0.056, 0.216, 0.013, black, 0.011)
        for idx, h in enumerate((-0.297, 0.035)):
            depth = 0.297
            centre = f.at(0, h, depth)
            r = (0.085, 0.091)[idx]
            rod(centre + f.u * 0.205, centre + f.u * (L - 0.205), r, satin if idx else rib, 40)
            for u, sign in [(0.224, 1), (L - 0.231, -1)]:
                start = centre + u * f.u
                axis = f.u * sign
                lathe(
                    start,
                    axis,
                    [
                        (-0.008, 0.127),
                        (0.009, 0.136),
                        (0.074, 0.136),
                        (0.093, 0.123),
                        (0.094, 0.112),
                        (0.114, 0.11),
                        (0.13, r - 0.003),
                    ],
                    heavy,
                    24,
                    False,
                )
                lathe(
                    start,
                    axis,
                    [(0.031, 0.134), (0.037, 0.139), (0.048, 0.139), (0.052, 0.134)],
                    nickel,
                    32,
                    False,
                )
                cyl(*(start + axis * 0.134), r + 0.008, 0.033, bronze, axis, 32)
                for dz in (-0.054, 0.054):
                    lock = start + axis * 0.055 + f.normal * 0.134 + f.up * dz
                    cyl(*lock, 0.012, 0.018, rib, f.normal, 6)
            joint = 1.144 + idx * 0.293

            def sleeve(offset, width, outer, mat, count=24):
                base = centre + f.u * (joint + offset)
                lathe(
                    base,
                    f.u,
                    [
                        (-width * 0.5, r - 0.002),
                        (-width * 0.5 + 0.012, outer),
                        (width * 0.5 - 0.012, outer),
                        (width * 0.5, r - 0.002),
                    ],
                    mat,
                    count,
                    False,
                )

            sleeve(0, 0.297, 0.099, coal)
            for side in (-1, 1):
                sleeve(side * 0.067, 0.103, 0.118, oxide if idx else bronze, 12)
                sleeve(side * 0.136, 0.043, 0.108, nickel)
                for shift in (0.034, 0.057, 0.099):
                    # Shallow circumferential tooling, clear of the flats
                    # on the 12-sided union and the neighbouring seals.
                    sleeve_r = 0.119
                    lathe(
                        centre + f.u * (joint + side * shift),
                        f.u,
                        [(-0.0021, sleeve_r), (0.0021, sleeve_r)],
                        brass if idx else heavy,
                        12,
                        False,
                    )
            # Two colour-coded swages and directional paint following the
            # curvature of the pipe. Both fit between the existing clamps.
            code = enamel if idx else bronze
            for offset, thickness in [(0, 0.021), (0.034, 0.009), (0.151, 0.007)]:
                start = centre + f.u * (1.674 + offset)
                lathe(
                    start,
                    f.u,
                    [
                        (0, r - 0.001),
                        (0.002, r + 0.003),
                        (thickness, r + 0.003),
                        (thickness + 0.002, r - 0.001),
                    ],
                    code,
                    32,
                    False,
                )
            for axis in (1.727, 1.773):
                xy = []
                for k in range(7):
                    a = (k - 3) * 0.081
                    u = axis + 0.021 * (1 - abs(k - 3) / 3)
                    for off in (0, 0.009):
                        xy.append(f.at(u + off, h + (r + 0.0018) * sin(a), depth + (r + 0.0018) * cos(a)))
                put(xy, [(k, k + 1, k + 3, k + 2) for k in range(0, 12, 2)], chalk)
            for u in (0.665, L - 0.572):
                band = centre + f.u * u
                f.panel(u, h, 0.173, 0.11, 0.209, 0.081, heavy, 0.022)
                lathe(
                    band,
                    f.u,
                    [(-0.048, r - 0.001), (-0.038, r + 0.018), (0.038, r + 0.018), (0.048, r - 0.001)],
                    oxide,
                    24,
                    False,
                )
                f.panel(u, h, depth + r + 0.01, 0.091, 0.089, 0.021, iron, 0.017)
                f.fastener(u, h, depth + r + 0.032, 0.019, nickel)
                for s in (-1, 1):
                    cyl(*(band + f.u * 0.054 * s), r + 0.01, 0.006, bronze, f.u, 28)
        # Recessed valves and removable inspection doors above the pipe bed.
        f.panel(L * 0.5, 0.444, 0.153, L - 0.034, 0.488, 0.119, coal, 0.052, 0.017)
        for u, width in [(0.423, 0.764), (1.248, 0.851), (2.11, 0.817)]:
            f.panel(u, 0.451, 0.262, width, 0.421, 0.064, heavy, 0.059, 0.016)
            for side in (-1, 1):
                f.fastener(u + side * (width * 0.5 - 0.063), 0.338, 0.331, 0.022)
                f.fastener(u + side * (width * 0.5 - 0.063), 0.563, 0.331, 0.022)
        louvre(f, 0.485, 0.45, 0.323, 0.409, 0.299, 4)
        louvre(f, 2.11, 0.45, 0.323, 0.563, 0.299, 4)
        f.panel(1.248, 0.451, 0.32, 0.604, 0.309, 0.017, black, 0.033)
        f.panel(1.248, 0.451, 0.334, 0.563, 0.26, 0.042, iron, 0.028, 0.008)
        f.panel(1.292, 0.456, 0.375, 0.313, 0.056, 0.011, coal)
        for k in range(3):
            f.panel(1.173 + k * 0.065, 0.456, 0.383, 0.041, 0.014, 0.008, [teal, amber, oxide][k])
        for height in (0.383, 0.526):
            f.panel(0.978, height, 0.377, 0.073, 0.063, 0.021, heavy, 0.009, 0.005)
            cyl(*f.at(0.969, height, 0.404), 0.015, 0.073, bronze, Z, 16)
            for sign in (-1, 1):
                cyl(*f.at(0.969, height + 0.027 * sign, 0.404), 0.018, 0.011, nickel, Z, 16)
        f.panel(1.492, 0.451, 0.374, 0.048, 0.145, 0.035, oxide, 0.009, 0.005)
        f.panel(1.492, 0.451, 0.409, 0.034, 0.064, 0.014, bronze, 0.007, 0.003)
        for i in range(13):
            width = 0.009 if i % 4 else 0.004
            f.panel(1.192 + 0.012 * i, 0.387, 0.376, width, 0.025, 0.002, plate)
        marker(f, 1.283, 0.229, 0.276, 0.244)
        for u in (0.083, 0.819, 1.683, L - 0.096):
            f.panel(u, 0.687, 0.226, 0.1, 0.164, 0.138, iron, 0.013, 0.009)
            f.fastener(u, 0.697, 0.366, 0.023)
        for h in (0.207, 0.697):
            rod(f.at(0.05, h, 0.297), f.at(L - 0.08, h, 0.297), 0.022, iron, 10)

    def utility_cover(f, mid, step):
        # A reinforced access hatch over the original solid truss bay.
        w = step - 0.169
        f.panel(mid, 0.047, 0.357, w, 0.733, 0.018, black, 0.071)
        f.panel(mid, 0.047, 0.372, w - 0.031, 0.694, 0.034, iron, 0.057, 0.012)
        louvre(f, mid - 0.035, -0.009, 0.404, w * 0.631, 0.356, 5)
        f.panel(mid - 0.057, 0.261, 0.401, w * 0.469, 0.069, 0.018, heavy, 0.021)
        f.panel(mid - 0.069, 0.264, 0.417, w * 0.341, 0.024, 0.009, rubber)
        f.panel(mid, -0.246, 0.402, w * 0.363, 0.039, 0.016, plate, 0.006)
        for side in (-1, 1):
            for z in (-0.228, 0.324):
                f.fastener(mid + side * (w * 0.5 - 0.088), z, 0.408, 0.024)
            h = 0.019 + side * 0.167
            x = mid - w * 0.5 + 0.021
            f.panel(x, h, 0.396, 0.125, 0.098, 0.042, plate, 0.013)
            cyl(*f.at(x - 0.023, h, 0.442), 0.034, 0.161, heavy, Z, 10)
            cyl(*f.at(x - 0.023, h, 0.441), 0.037, 0.032, brass, Z, 10)
        latch = mid + w * 0.5 - 0.117
        f.panel(latch, 0.018, 0.399, 0.122, 0.229, 0.066, heavy, 0.024, 0.015)
        f.panel(latch, 0.044, 0.462, 0.076, 0.125, 0.013, coal, 0.014)
        f.panel(latch, -0.013, 0.472, 0.059, 0.057, 0.023, plate, 0.011)

    def truss(f, mid, high, step, j, rich):
        # Match the baseline and the pitch used by wall(). Narrow returns
        # turn each rectangular diagonal into a welded structural section.
        h = high - 0.114
        dz = h + 0.423
        run = step * 0.5 - 0.064
        length = math.hypot(run, dz)
        for sign in (-1, 1):
            v = f.u * (sign * run / length) + f.up * (dz / length)
            band = f.tilt(f.at(mid, -0.423, 0), v, f.normal.cross(v))
            band.panel(length * 0.5, 0, 0.379, length - 0.116, 0.061, 0.012, heavy)
            if rich:
                band.panel(length * 0.53, -0.021, 0.389, length - 0.239, 0.011, 0.009, plate)
                band.panel(length - 0.185, 0, 0.384, 0.066, 0.096, 0.028, iron)
                band.fastener(length - 0.185, 0, 0.415, 0.018)
            x = mid + run * sign
            f.panel(x - sign * 0.042, h - 0.013, 0.372, 0.175, 0.123, 0.032, iron, 0.027, 0.008)
            f.fastener(x - sign * 0.032, h - 0.011, 0.406, 0.023)
        if j % 3:
            f.panel(mid, -0.406, 0.366, 0.291, 0.149, 0.047, iron, 0.042, 0.012)
            for sign in (-1, 1):
                f.fastener(mid + sign * 0.073, -0.405, 0.415)
        else:
            for sign in (-1, 1):
                f.panel(mid + sign * 0.173, -0.411, 0.386, 0.049, 0.129, 0.062, plate, 0.009)
                f.fastener(mid + sign * 0.173, -0.411, 0.449, 0.014, heavy)
            f.panel(mid, -0.359, 0.382, 0.31, 0.026, 0.069, iron)
        if rich:
            # Crimped collars behind the open truss. Each sits on the
            # corresponding rail rather than on the brace in front of it.
            for z, r in ((-0.31, 0.071), (-0.129, 0.084), (0.064, 0.104)):
                x = mid + 0.12 + (0.056 if z < 0 else -0.226)
                lathe(
                    f.at(x, z, 0.197),
                    f.u,
                    [(-0.053, r - 0.004), (-0.044, r + 0.016), (0.044, r + 0.016), (0.053, r - 0.004)],
                    iron if z < 0 else plate,
                    12,
                    False,
                )

    def rail(start, end, high, rich=False, skip=()):
        f = Skin(start, end)
        bays = max(1, round(f.length / 1.36))
        step = f.length / bays
        for j in range(bays):
            if j in skip:
                continue
            left, mid = j * step, (j + 0.5) * step
            # Deep joint and capped bolt retainers on the vertical ties.
            f.panel(left, -0.008, 0.353, 0.085, 0.606, 0.018, heavy, 0.016)
            f.panel(left, -0.011, 0.369, 0.038, 0.431, 0.011, black)
            if rich:
                for h in (-0.306, 0.282):
                    f.panel(left, h, 0.348, 0.124, 0.091, 0.04, plate, 0.019)
                    f.fastener(left, h, 0.391, 0.019, iron)
                f.panel(mid, -0.539, 0.236, step - 0.074, 0.068, 0.046, heavy, 0.014, 0.007)
                f.panel(mid, high - 0.071, 0.235, step - 0.184, 0.049, 0.024, coal)
                for k in (-1, 1):
                    f.fastener(mid + step * 0.357 * k, -0.539, 0.283, 0.017)
                # Machined seam guards on the exposed upper rail.
                x, y, _ = f.at(left + 0.035, 0, 0.017)
                a = math.atan2(f.u.y, f.u.x)
                box(x, y, high + 0.057, 0.188, 0.45, 0.047, heavy, 0.006, a, 0.022)
                for k in (-1, 1):
                    bolt(*f.at(left + 0.034, high + 0.084, 0.018 + 0.147 * k), 0.021)
            if (j + 1) % 4 == 0 or step < 0.81:
                utility_cover(f, mid, step)
            else:
                truss(f, mid, high, step, j, rich)

    def outside_rails():
        # Leave the docking cradle, plasma bells and sloped nose clear.
        rail((-7.89, -5.13), (-2.369, -5.13), 0.55, True)
        rail((3.381, PILOT_STARBOARD), (6.22, PILOT_STARBOARD), PILOT_SILL, True, (0, 3))
        rail((-6.442, 5.222), (-0.691, 5.222), 0.464, True)
        rail((6.22, -0.051), (2.18, -0.051), 0.604)
        rail((-1, 0.198), (-7.86, 0.198), 0.54)
        rail((-3.454, 9.433), (-5.81, 9.433), 0.61)
        rail((8.603, 5.474), (8.603, 6.584), 0.621)
        rail((7.867, 7.247), (3.368, 7.247), 0.57)

    def docking_collar():
        # The airlock is closed by concentric seats and two recessed leaves.
        # Axis distances point toward the exterior, along -Y.
        origin = V((2.627, -5.557, 0.31))
        axis = V((0, -1, 0))
        front = Skin((2.627, -5.557), (3.627, -5.557))
        front.origin = origin

        def seat(profile, finish, n=64):
            lathe(origin, axis, profile, finish, n, False)

        def arc(center, half, r, width, d, depth, finish, n):
            rings = []
            for k in range(n + 1):
                t = center + half * (2 * k / n - 1)
                radial = V((cos(t), 0, sin(t)))
                rings.append(
                    [origin + axis * (d + x) + radial * (r + y) for x, y in corners(depth, width, 0)]
                )
            loft(rings, finish)

        seat(
            [
                (0.124, 0.741),
                (0.144, 0.758),
                (0.181, 0.747),
                (0.197, 0.739),
                (0.204, 0.722),
                (0.204, 0.656),
                (0.194, 0.624),
                (0.157, 0.602),
            ],
            plate,
        )
        seat([(0.188, 0.654), (0.211, 0.647), (0.212, 0.61), (0.168, 0.591)], coal)
        seat([(0.168, 0.595), (0.175, 0.588), (0.163, 0.579), (0.04, 0.562)], iron)
        seat([(0.121, 0.579), (0.126, 0.566), (0.108, 0.561), (0.103, 0.578)], brass)
        seat(
            [
                (-0.081, 0.482),
                (-0.033, 0.513),
                (0.03, 0.495),
                (0.043, 0.452),
                (0.044, 0.416),
                (0.031, 0.386),
                (-0.072, 0.371),
            ],
            heavy,
            48,
        )
        seat([(0.036, 0.483), (0.05, 0.468), (0.051, 0.435), (0.039, 0.432)], iron, 48)
        cyl(2.627, -5.539, 0.31, 0.395, 0.043, coal, Y, 48)
        # Raised rim of the split hatch, two release handles, travel slots.
        leaf = front.tilt(origin, (cos(0.38), 0, sin(0.38)), (-sin(0.38), 0, cos(0.38)))
        leaf.panel(0, 0, 0.001, 0.037, 0.763, 0.014, black)
        for sign in (-1, 1):
            leaf.panel(sign * 0.027, 0, 0.002, 0.019, 0.739, 0.021, heavy)
            leaf.panel(sign * 0.128, 0, 0.001, 0.092, 0.24, 0.022, black, 0.023)
            leaf.panel(sign * 0.134, 0, 0.016, 0.032, 0.182, 0.028, iron, 0.012)
            for h in (-0.071, 0.071):
                leaf.fastener(sign * 0.134, h, 0.045, 0.012)
            arc(sign * pi * 0.5, 0.245, 0.335, 0.041, 0.012, 0.022, iron, 7)
            arc(sign * pi * 0.5, 0.174, 0.335, 0.012, 0.023, 0.006, brass, 5)
        for i in range(8):
            a = tau * (i + 0.5) / 8
            radial = V((cos(a), 0, sin(a)))
            tangent = V((-sin(a), 0, cos(a)))
            dog = front.tilt(origin + radial * 0.785, tangent, -radial)
            dog.panel(0, 0, 0.077, 0.176, 0.126, 0.146, heavy, 0.027, 0.022)
            dog.panel(0, 0, 0.217, 0.126, 0.082, 0.024, iron, 0.018, 0.006)
            dog.fastener(0, 0, 0.246, 0.023, brass)
            # Bayonet segments form a single interrupted light ring.
            arc(a, 0.215, 0.627, 0.035, 0.216, 0.015, black, 7)
            arc(a, 0.151 if i % 2 else 0.113, 0.627, 0.018, 0.225, 0.007, amber, 7)
            arc(a, 0.205, 0.751, 0.015, 0.138, 0.066, iron, 8)
            for s in (-1, 1):
                th = a + s * 0.23
                front.fastener(0.45 * cos(th), 0.45 * sin(th), 0.054, 0.018, plate)
        for side in (-1, 1):
            x = side * 0.852
            front.panel(x, 0.018, 0.073, 0.146, 0.669, 0.059, heavy, 0.033, 0.009)
            front.panel(x, 0.019, 0.13, 0.066, 0.456, 0.016, black, 0.018)
            for h in (-0.45, 0.55):
                front.panel(x, h, 0.227, 0.201, 0.124, 0.027, heavy, 0.019, 0.01)
                front.fastener(x, h, 0.258, 0.027)
                for sign in (-1, 1):
                    front.fastener(x + sign * 0.073, h, 0.258, 0.014, iron)
            for h in (-0.251, 0.286):
                front.panel(x, h, 0.125, 0.116, 0.074, 0.031, plate, 0.016)
                front.fastener(x, h, 0.157, 0.021, coal)

    def cap_rails():
        for x, y, length in [
            (-5.009, -5.164, 1.524),
            (0.112, -4.651, 1.337),
            (5.394, -4.646, 1.067),
            (-2.321, 5.195, 1.531),
        ]:
            face = Skin((x, y), (x + 1, y))
            for sign in (-1, 1):
                end = sign * length * 0.727
                face.panel(end, 0.976, 0.206, 0.293, 0.134, 0.028, heavy, 0.019, 0.008)
                face.panel(end, 0.976, 0.232, 0.156, 0.049, 0.009, black)
                for k in (-1, 1):
                    face.fastener(end + 0.105 * k, 0.976, 0.236, 0.02)
                    bolt(x + end, y + 0.135 * k, 1.072, 0.023)
                mid = sign * length * 0.325
                width = length * 0.643 - 0.242
                face.panel(mid, 0.993, 0.162, width, 0.094, 0.019, iron, 0.014, 0.006)
                face.panel(mid, 0.995, 0.179, width - 0.056, 0.035, 0.011, coal)
                box(x + mid, y, 1.078, width, 0.246, 0.024, iron, 0.005, cut=0.024)
                box(x + mid, y, 1.092, width - 0.131, 0.069, 0.013, black)
                for k in (-1, 1):
                    bolt(x + mid + k * (width * 0.5 - 0.046), y, 1.091, 0.02)
                # Heel of the angled support below the short cantilever.
                foot = length * 0.491 * sign
                face.panel(foot, 0.659, 0.081, 0.182, 0.135, 0.044, plate, 0.022, 0.006)
                face.fastener(foot, 0.659, 0.13, 0.029, coal)
            box(x, y, 1.061, 0.142, 0.361, 0.089, heavy, 0.013)
            for dy in (-0.107, 0.107):
                bolt(x, y + dy, 1.111, 0.027)

    def corner_plates(start, end, top, service=False):
        # Formed straps follow each facet of the pressure armour. They do
        # not spill onto the edges of the neighbouring straight module.
        base = Skin(start, end)
        width = base.length
        profile = [(0.059, -0.822), (0.393, -0.367), (0.495, 0.554), (0.382, 0.87), (0.142, top)]
        for i, ((d1, z1), (d2, z2)) in enumerate(zip(profile, profile[1:])):
            along = base.up * (z2 - z1) + base.normal * (d2 - d1)
            height = along.length
            face = base.tilt(base.at(0, z1, d1), base.u, along)
            if height < 0.23:
                continue
            face.panel(width * 0.5, height - 0.022, 0.008, width - 0.053, 0.042, 0.033, iron, 0.006, 0.004)
            for u in (0.068, width - 0.068):
                face.panel(u, height * 0.49, 0.007, 0.124, height * 0.288, 0.052, plate, 0.021, 0.009)
                face.fastener(u, height * 0.49, 0.061, 0.022, coal)
            if i == 1 and service:
                u = width * 0.5
                face.panel(u, 0.469, 0.009, width - 0.292, 0.648, 0.038, black, 0.076)
                face.panel(u, 0.469, 0.042, width - 0.329, 0.607, 0.036, heavy, 0.064, 0.012)
                face.panel(u, 0.504, 0.076, width - 0.484, 0.222, 0.02, coal, 0.036)
                for side in (-1, 1):
                    face.panel(u, 0.497 + side * 0.041, 0.094, width - 0.563, 0.026, 0.021, plate)
                    for h in (0.262, 0.682):
                        face.fastener(u + side * 0.212, h, 0.081, 0.027)
                face.panel(u, 0.304, 0.075, 0.246, 0.056, 0.02, iron)
                for n in (-1, 0, 1):
                    face.panel(u + n * 0.057, 0.304, 0.093, 0.03, 0.014, 0.007, chalk)
            elif i in (1, 3):
                for u in (width * 0.23, width * 0.77):
                    face.fastener(u, height - 0.025, 0.044, 0.018, heavy)

    def shoulders():
        # A corner plate and all of its nuts belong to the same room.
        # A centroid test left seven pieces of bay 10 beside cabin 01.
        use(10)
        corner_plates((-8.872, -4.24), (-7.835, -5.105), 1.27)
        corner_plates((-2.457, -5.118), (-1.682, -4.589), 0.99, True)
        corner_plates((-7.812, 0.223), (-8.798, -0.607), 2.309)
        use(13)
        corner_plates((7.685, 2.906), (8.603, 3.742), 1.837)
        # Local returns on the large oblique contact guards. Corner locks
        # are mounted on a narrow steel seam, clear of the ochre field.
        for p, q, r in [
            ((-7.222, 8.906, 0.831), (-6.987, 9.736, 0.909), (-5.353, 9.588, 2.45)),
            ((1.326, 6.995, 1.456), (1.468, 7.759, 1.521), (3.155, 7.369, 2.461)),
        ]:
            use(17 if p[0] < 0 else 13)
            a, b, c = map(V, (p, q, r))
            u = (b - a).normalized()
            n = u.cross(c - b).normalized()
            if n.dot(V((-0.465, -0.761, 0.455))) < 0:
                n = -n
            face = Skin((0, 0), (1, 0)).tilt(a, u, n.cross(u))
            span = (b - a).length
            face.panel(span * 0.5, 0, -0.025, span - 0.043, 0.074, 0.077, heavy, 0.014, 0.011)
            for mid in (0.128, span - 0.128):
                face.panel(mid, 0, 0.037, 0.173, 0.119, 0.039, iron, 0.022, 0.006)
                face.fastener(mid, 0, 0.079, 0.023)
        use()

    def plasma_bands():
        # Retaining bands, inspection tabs and fasteners on the OUTSIDE of
        # each nozzle. The liquid-blue bore remains completely unobstructed.
        for i in range(3):
            x = -10.179 - i * 0.061
            y = -0.408 - 1.619 * i
            base = V((x, y, 0.901))
            lathe(base, X, [(0.34, 0.56), (0.355, 0.577), (0.392, 0.58), (0.403, 0.567)], iron, 36, False)
            lathe(base, X, [(0.331, 0.551), (0.338, 0.579), (0.348, 0.572)], rib, 36, False)
            for k in range(10):
                a = tau * (k + 0.24) / 10
                radial = V((0, cos(a), sin(a)))
                tangent = V((0, -sin(a), cos(a)))
                surface = Skin((0, 0), (1, 0)).tilt(base, tangent, X)
                surface.panel(0, 0.476, 0.557, 0.097, 0.149, 0.035, heavy, 0.024, 0.01)
                surface.fastener(0, 0.489, 0.594, 0.021, plate)
                cyl(*(base + radial * 0.501 + V(X) * -0.027), 0.017, 0.031, iron, X, 6)
        # Sleeve the free ends of the two returns and tie them to the
        # outboard bell housings, including the projecting upper corner.
        for y, sgn in ((0.287, 1), (-4.315, -1)):
            box(-9.066, y, -0.043, 0.203, 0.144, 1.002, heavy, 0.023)
            box(-9.064, y, 0.311, 0.292, 0.189, 0.243, iron, 0.027)
            for h in (-0.213, -0.406):
                cyl(-9.086, y + sgn * 0.042, h, 0.096, 0.161, iron, Y, 16)
                cyl(-9.086, y + sgn * 0.123, h, 0.072, 0.028, heavy, Y, 12)
                cyl(-9.086, y + sgn * 0.139, h, 0.028, 0.014, brass, Y, 6)
            for h in (0.286, -0.472):
                cyl(-9.164, y, h, 0.034, 0.035, plate, X, 6)
        # Short transverse saddles on the rails between the bells.
        for j in range(2):
            y = -1.218 - j * 1.619
            for h in (-0.213, -0.406):
                lathe(
                    (-9.086, y, h),
                    Y,
                    [(-0.092, 0.069), (-0.087, 0.094), (0.087, 0.094), (0.092, 0.069)],
                    iron,
                    14,
                    False,
                )
            box(-9.205, y, -0.301, 0.095, 0.156, 0.424, heavy, 0.012)
            for h in (-0.209, -0.399):
                cyl(-9.253, y, h, 0.031, 0.033, rib, X, 6)

    outside_rails()
    cap_rails()
    shoulders()
    use(10, -3)
    plasma_bands()
    use(1)
    with close_surface(1.08):
        trunk_lines()
    area(-0.483, -6.477, 0.97, 2.584, 13.5, "c2d9ef", (-0.443, -4.914, 0.028), 0.276)
    area(0.81, -5.969, -0.217, 0.987, 2.7, "ffd199", (-0.152, -4.934, -0.149), 0.112)

    # BEGIN docking collar. Only this call belongs to the optional 1–2 joint.
    use(1, -2)
    with recessed_collar():
        docking_collar()
    use()
    # END docking collar.


keel_fittings()
