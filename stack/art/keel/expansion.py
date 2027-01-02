"""Outer decks, command rotunda and interlocks for the complete 26-room plan."""


# Keep the base rail fixed. High panels carry their outward normal for the viewer.
def bulkhead(a, b, external, mark=False):
    global part, wall_code
    x, y = a
    L = (V(b) - V(a)).length
    if L < 0.042:
        return
    theta = math.atan2(b[1] - a[1], b[0] - a[0])
    front = cos(theta) > 0.13 or sin(theta) < -0.68

    def pt(u, d, h):
        return (*local(x, y, theta, u, d), h)

    def panel(u, z, dep, w, d, h, m):
        # The broad hidden liner stays in the shared shell. The visible
        # service plates, seals and luminaires use this room's own map.
        facing = abs(dep) > 0.09 and L > 0.7 and w > 0.02
        weight = (0.49 if w * h > 0.12 else 0.79) if facing else 0
        with close_surface(weight):
            box(*pt(u, dep, z), w, d, h, m, 0, theta)

    part = "Frame"
    panel(L * 0.5, -0.107, 0, L, 0.241, 1.132, heavy)
    panel(L * 0.5, 0.474, 0.0, L, 0.271, 0.076, plate)
    panel(L * 0.5, -0.583, -0.126, L, 0.119, 0.086, plate)
    n = max(1, round(L / 1.624))
    step = L / n
    for j in range(n):
        u = step * (j + 0.5)
        if mark and external:
            panel(u, -0.017, -0.158, step - 0.012, 0.091, 0.793, gold)
            for v in [-0.256, 0.11]:
                beam(pt(u + v, -0.21, -0.412), pt(u + v + 0.201, -0.21, 0.378), 0.151, 0.026, heavy)
        elif L > 0.71:
            panel(u, -0.046, -0.153, step - 0.044, 0.086, 0.771, coal)
            panel(u, 0.134, -0.215, step * 0.87, 0.055, 0.092, brass)
            beam(
                pt(u - step * 0.43, -0.216, -0.44), pt(u + step * 0.43, -0.216, 0.359), 0.117, 0.083, plate
            )
            if not j % 2:
                panel(u, -0.481, -0.215, 0.25, 0.054, 0.033, amber)
        panel(u, 0.525, 0.0, step - 0.026, 0.294, 0.048, iron)
        panel(u - step * 0.5, -0.027, -0.133, 0.111, 0.221, 0.897, plate)
        if L > 0.75:
            panel(u, 0.552, 0.009, step - 0.097, 0.159, 0.023, heavy)
            for sign in (-1, 1):
                pos = u + step * 0.383 * sign
                cyl(*pt(pos, 0.007, 0.564), 0.024, 0.011, rib, Z, 6)
                panel(pos, 0.347, -0.191, 0.067, 0.068, 0.094, iron)
            if j % 3 == 1:
                panel(u, 0.239, -0.225, step * 0.389, 0.039, 0.105, black)
                for k in range(4):
                    panel(
                        u + (k - 1.5) * 0.061,
                        0.245,
                        -0.251,
                        0.021,
                        0.014,
                        0.061,
                        brass if k == 0 else plate,
                    )
    part = "Roof" if front else "North"
    wall_code = wall_direction(theta)
    panel(L * 0.5, 1.444, 0, L, 0.174, 1.865, heavy)
    panel(L * 0.5, 2.389, 0, L, 0.296, 0.13, iron)
    panel(L * 0.5, 2.451, 0.046, L, 0.057, 0.034, brass)
    for j in range(n):
        u = (j + 0.5) * step
        panel(u - step * 0.473, 1.57, 0.074, 0.102, 0.152, 1.687, coal)
        panel(u - step * 0.473, 2.36, 0.021, 0.232, 0.352, 0.237, plate)
        if L > 0.7:
            panel(u, 1.439, 0.103, step * 0.778, 0.073, 1.236, iron)
            panel(u, 2.12, 0.167, step * 0.762, 0.128, 0.11, black)
            panel(u, 0.769, 0.133, step * 0.807, 0.09, 0.071, coal)
            panel(u, 1.979, 0.153, step * 0.671, 0.041, 0.021, brass)
            for sign in (-1, 1):
                panel(u + sign * step * 0.366, 1.37, 0.153, 0.031, 0.052, 1.133, heavy)
                panel(u + sign * step * 0.31, 1.875, 0.146, 0.041, 0.031, 0.041, plate)
            if j % 2:
                for n0 in range(3):
                    panel(u, 1.149 + n0 * 0.054, 0.149, step * 0.35, 0.029, 0.022, heavy)
            if not j % 2:
                panel(u, 2.069, 0.232, step * 0.461, 0.045, 0.031, warm)
            if external and not mark:
                panel(u, 1.607, -0.123, step * 0.764, 0.114, 0.574, black)
                panel(u, 1.606, -0.189, step * 0.583, 0.029, 0.161, amber)
                panel(u, 1.597, -0.21, 0.052, 0.035, 0.344, coal)
                # Pressure cage and the maintenance catches just below it.
                for sign in (-1, 1):
                    box(*pt(u, -0.197, 1.607 + sign * 0.207), step * 0.698, 0.049, 0.042, plate, 0.006, theta)
                    box(*pt(u + sign * step * 0.34, -0.197, 1.607), 0.036, 0.048, 0.393, iron, 0, theta)
                if step > 0.8:
                    coaming(pt, u, -0.104, step, 1.119, theta)
            else:
                for k in range(3):
                    panel(u, 1.461 + k * 0.102, -0.127, step * 0.469, 0.057, 0.05, coal)
    wall_code = 0
    part = "Frame"


def ports_for(idx):
    for k in plan["links"]:
        if k["a"] == idx:
            yield (k["b"], V(k["start"]))
        elif k["b"] == idx:
            yield (k["a"], V(k["end"]))


def service_floor(number, x, y, w, d, slots):
    # Fine inlaid strips between the pressure plates. Keep the tread flush:
    # no raised object may change the route between sockets.
    edge = 0.46 if number not in (26, 3) else 1.26 if number == 26 else 1.39
    width = w - 2 * edge
    depth = d - 0.89
    if number == 3:
        depth -= 1.82
    nx = max(3, round(width / 1.34))
    ny = max(2, round(depth / 1.01))
    dx, dy = width / nx, depth / ny
    for i in range(nx):
        u = x - width * 0.5 + dx * (i + 0.5)
        for j in range(ny):
            v = y - depth * 0.5 + dy * (j + 0.5)
            if number == 3 and math.hypot(u - x, v - y) < 2.61:
                continue
            # Recessed seam on all four edges, with a contrasting chamfer.
            if i > 0:
                box(u - dx * 0.5, v, 0.035, 0.014, dy - 0.018, 0.006, coal)
                box(u - dx * 0.5 + 0.011, v, 0.035, 0.006, dy - 0.027, 0.005, plate)
            if j > 0:
                box(u, v - dy * 0.5, 0.035, dx - 0.021, 0.012, 0.006, coal)
            for sign in (-1, 1):
                xx, yy = u + sign * (dx * 0.5 - 0.058), v - dy * 0.5 + 0.052
                cyl(xx, yy, 0.036, 0.022, 0.009, coal, Z, 8)
                cyl(xx, yy, 0.041, 0.012, 0.004, rib if j % 2 else plate, Z, 6)
            if (i + j * 3 + number) % 7 == 1:
                box(u - 0.22 * dx, v + 0.35 * dy, 0.037, 0.247, 0.064, 0.008, coal, cut=0.021)
                box(u - 0.22 * dx, v + 0.35 * dy, 0.04, 0.169, 0.018, 0.007, iron)
                for sign in (-1, 1):
                    box(u - 0.22 * dx + sign * 0.088, v + 0.35 * dy, 0.041, 0.019, 0.047, 0.006, brass)
    for _, port_at in slots:
        horizontal = abs(port_at.x - x) > w * 0.5 - 0.03
        ax, ay = ((1 if port_at.x > x else -1), 0) if horizontal else (0, (1 if port_at.y > y else -1))
        bearing = math.atan2(ay, ax)
        for sign in (-1, 1):
            a = port_at.x - ax * 0.423 - ay * 0.588 * sign
            b = port_at.y - ay * 0.423 + ax * 0.588 * sign
            box(a, b, 0.045, 0.342, 0.095, 0.016, coal, 0.002, bearing, cut=0.014)
            for offset in (-0.091, 0, 0.091):
                box(
                    a + ax * offset,
                    b + ay * offset,
                    0.056,
                    0.058,
                    0.077,
                    0.009,
                    brass if offset else paint,
                    0,
                    bearing - 0.31,
                )
        box(
            port_at.x - ax * 0.317,
            port_at.y - ay * 0.317,
            0.044,
            0.133,
            0.881,
            0.013,
            heavy,
            0.003,
            bearing,
        )
        for j in range(-4, 5):
            box(
                port_at.x - ax * 0.317 - ay * j * 0.09,
                port_at.y - ay * 0.317 + ax * j * 0.09,
                0.052,
                0.089,
                0.044,
                0.005,
                iron,
                0,
                bearing,
            )


def shell_for(row):
    global part
    number = row["id"]
    x = row["x"]
    y = row["y"]
    w = row["w"]
    d = row["d"]

    def outline(inset=0.0):
        h = 1.9 if number == 3 else 0.24 if number == 24 else 0.44
        if number == 26:
            # The forward lounge itself narrows to the observation port. Its
            # two aft sockets remain on the same plane as the other decks.
            a, b = w / 2 - inset, d / 2 - inset
            return [
                (x - a + 0.32, y - b),
                (x + 1.39 - inset * 0.3, y - b),
                (x + a, y - 1.58 + inset * 0.43),
                (x + a, y + 1.58 - inset * 0.43),
                (x + 1.39 - inset * 0.3, y + b),
                (x - a + 0.32, y + b),
                (x - a, y + b - 0.32),
                (x - a, y - b + 0.32),
            ]
        return cutrect(
            x - w / 2 + inset,
            y - d / 2 + inset,
            x + w / 2 - inset,
            y + d / 2 - inset,
            max(h - inset * 0.45, 0.083),
        )

    footprint = outline()
    use(number)
    part = "Frame"
    prism(footprint, -0.29, 0.607, heavy)
    prism(outline(0.165), -0.699, 0.331, coal)
    prism(outline(0.322), -0.818, 0.119, iron)
    with close_surface(0.58):
        prism(outline(0.057), 0.017, 0.034, deck)
    slots = list(ports_for(number))
    for i, start in enumerate(footprint):
        stop = footprint[(i + 1) % len(footprint)]
        a, b = V(start), V(stop)
        axis = (b - a).normalized()
        openings = []
        for peer, point in slots:
            t = (point - a).dot(axis)
            if 0.748 < t < (b - a).length - 0.748 and (point - a - axis * t).length < 0.021:
                openings.append((t, peer, point))
        edge = a
        for _, peer, point in sorted(openings):
            bulkhead(edge, point - axis * 0.754, True)
            use(number, -peer)
            bulkhead(point - axis * 0.754, point + axis * 0.754, True)
            use(number)
            edge = point + axis * 0.754
        bulkhead(edge, b, True, i in (1, 5, 7))
    # Keep the lounge trim, underside plates and lid completely inside its angled walls.
    if number == 26:
        for sign in [-1, 1]:
            box(x - 0.737, y + sign * 2.861, 0.035, 4.567, 0.084, 0.012, brass)
            beam(
                (x + 1.55, y + sign * 2.861, 0.039),
                (x + 3.128, y + sign * 1.517, 0.039),
                0.084,
                0.012,
                brass,
            )
        prism(outline(0.451), -0.884, 0.093, heavy)
        part = "Roof"
        prism(outline(0.041), 2.474, 0.201, iron)
        prism(outline(0.209), 2.613, 0.138, plate)
        for sign in [-1, 1]:
            box(x - 0.781, y + sign * 2.847, 2.725, 4.538, 0.138, 0.114, coal)
            beam(
                (x + 1.49, y + sign * 2.847, 2.725), (x + 3.18, y + sign * 1.43, 2.725), 0.138, 0.114, brass
            )
        box(x - 2.809, y, 2.71, 0.223, 5.479, 0.133, iron)
        cyl(x, y, 2.736, 0.741, 0.134, heavy, Z, 24)
    else:
        standard_panels(number, x, y, w, d, outline)
    part = "Roof"
    roof_equipment(number, x, y, w, d)
    # Back to the active module for lighting and furnishings.

    part = "Interior"
    service_floor(number, x, y, w, d, slots)
    ambient = "ffbb77" if number not in [4, 9, 15, 16, 18, 21] else "bce4ff"
    area(
        x,
        y,
        2.601,
        min(w * 0.69, 4.01),
        63 if number != 24 else 27,
        ambient,
        (x, y, 0.387),
        min(d * 0.63, 3.254),
    )
    for sign in [-1, 1]:
        lamp(x + sign * w * 0.324, y + 0.174 * d, 1.631, ambient, 13, 0.447)
    if number == 3:
        command_lounge(x, y)
    elif number == 24:
        transit(x, y, w)
    else:
        furnish_room(number, x, y, w, d, [(o.x, o.y) for _, o in slots])


def standard_panels(number, x, y, w, d, outline):
    global part
    for sign in [-1, 1]:
        box(x, y + sign * (d * 0.5 - 0.513), 0.035, w - 1.901, 0.084, 0.012, brass)
        box(x + sign * (w * 0.5 - 0.56), y, 0.034, 0.063, d - 1.463, 0.013, coal)
        if number not in [3, 24]:
            for j in range(5):
                xx = x + (j - 2) * 1.152
                box(xx, y + sign * d * 0.199, -0.889, 1.122, d * 0.323, 0.095, plate if j == 3 else heavy)
                box(xx, y + sign * d * 0.199, -0.943, 0.746, 0.203, 0.047, black)
    part = "Roof"
    prism(outline(0.041), 2.474, 0.201, iron)
    if number != 3:
        for i in range(-2, 3):
            width = (w - 0.431) / 5
            box(
                x + width * i,
                y,
                2.613,
                width - 0.038,
                d - 0.716,
                0.138,
                plate if i % 3 else heavy,
                0.016,
                cut=0.097,
            )
        for sign in [-1, 1]:
            box(x, y + sign * (d / 2 - 0.643), 2.721, w - 1.048, 0.138, 0.114, coal)
            box(x + sign * 0.39 * w, y, 2.713, 0.353, d - 1.18, 0.102, iron)
            box(x + sign * 0.39 * w, y, 2.777, 0.211, d - 1.28, 0.037, brass)
        if number not in (4, 5, 6, 7, 8, 9, 14, 18, 19, 20, 22, 23, 24):
            cyl(x, y, 2.736, 0.741, 0.134, heavy, Z, 24)
            cyl(x, y, 2.831, 0.507, 0.071, plate, Z, 24)
            for k in range(8):
                socket_screw(x + 0.63 * cos(k * pi / 4), y + 0.63 * sin(k * pi / 4), 2.802, 0.026)
    else:
        for k, r in enumerate([4.16, 3.75, 3.49, 2.56, 1.77, 0.881]):
            cyl(x, y, 2.574 + k * 0.137, r, 0.171, [coal, brass, plate, heavy, iron, port][k], Z, 24)
        for k in range(16):
            a = tau * k / 16
            box(x + 3.187 * cos(a), y + 3.187 * sin(a), 3.003, 0.887, 0.186, 0.107, plate, 0, a)


def transit(x, y, w):
    for i in range(5):
        xx = x + (i - 2) * 1.339
        for ss in [-1, 1]:
            box(xx, y + ss * 1.07, 0.81, 0.187, 0.116, 1.523, iron)
            box(xx, y + ss * 1.062, 1.671, 0.277, 0.19, 0.423, heavy, 0.031)
            box(xx, y + ss * 1.031, 1.723, 0.197, 0.222, 0.221, amber)
            box(xx, y + ss * 0.87, 0.069, 1.226, 0.047, 0.034, brass)
    lamp(x, y, 1.848, "ffae4d", 14, 0.418)
    for off in [-2.437, 2.437]:
        skirting(x + off, y, 1.51, 0.181, pi * 0.5)


def command_lounge(x, y):
    # The outer ring is left clear. A continuous floor connects all four doors.
    for k, (r, h, m) in enumerate(
        [
            (3.167, 0.08, iron),
            (2.984, 0.128, brass),
            (2.932, 0.176, heavy),
            (1.817, 0.222, plate),
            (1.647, 0.268, deck),
        ]
    ):
        cyl(x, y, (h + 0.039) / 2, r, h - 0.039, m, Z, 32)
    for i in range(24):
        a = tau * i / 24
        ca = cos(a)
        sa = sin(a)
        box(x + 3.079 * ca, y + 3.079 * sa, 0.114, 0.082, 0.348, 0.021, warm if not i % 3 else iron, 0, a)
        box(x + 2.81 * ca, y + 2.81 * sa, 0.181, 0.162, 0.542, 0.032, iron, 0, a)
    # A raised navigation table and recessed deck beneath the star chart.
    for z, r, h, m in [
        (0.35, 1.054, 0.197, coal),
        (0.513, 0.991, 0.251, iron),
        (0.69, 0.922, 0.139, brass),
        (0.814, 1.15, 0.162, heavy),
        (0.91, 1.02, 0.05, sea),
        (0.952, 0.881, 0.068, blue),
        (0.994, 0.837, 0.03, sea),
    ]:
        cyl(x, y, z, r, h, m, Z, 32)
    for j in range(36):
        a = tau * j / 36
        box(
            x + 1.096 * cos(a),
            y + 1.096 * sin(a),
            0.912,
            0.048,
            0.098,
            0.037,
            teal if j % 2 else plate,
            0,
            a,
        )
    for i in range(12):
        a = tau * i / 12 + pi * 0.25

        if i in (1, 4, 7):
            continue

        # Local +Y points out of the chart ring. Seat padding uses the
        # same rounded contours and turned seam as the straight consoles.
        def station(u, r, z):
            return x + r * cos(a) + u * sin(a), y + r * sin(a) - u * cos(a), z

        def pane(r, z, wd, dp, ht, m, offset=0, edge=0, cut=0):
            box(*station(offset, r, z), wd, dp, ht, m, edge, a, cut)

        # The stepped turntable is 176 mm high beneath the swivel feet.
        base = station(0, 2.456, 0)
        lathe(
            base,
            Z,
            [
                (0.175, 0.24),
                (0.198, 0.253),
                (0.223, 0.246),
                (0.249, 0.157),
                (0.277, 0.124),
                (0.317, 0.097),
                (0.554, 0.097),
                (0.578, 0.197),
                (0.61, 0.207),
            ],
            coal,
            16,
        )
        for z, r, h, finish in [
            (0.224, 0.238, 0.013, brass),
            (0.423, 0.102, 0.191, iron),
            (0.541, 0.115, 0.025, brass),
        ]:
            cyl(*station(0, 2.456, z), r, h, finish, Z, 16)
        pane(2.453, 0.628, 0.525, 0.531, 0.043, iron, edge=0.009, cut=0.052)
        pane(2.773, 0.968, 0.065, 0.334, 0.612, heavy, edge=0.01, cut=0.022)
        for row in range(5):
            pane(2.813, 0.875 + 0.061 * row, 0.034, 0.226, 0.014, iron, cut=0.007)
        for t in (-0.124, 0.124):
            cyl(*station(t, 2.808, 1.204), 0.014, 0.013, brass, (cos(a), sin(a), 0), 6)
        pane(2.811, 1.203, 0.014, 0.182, 0.05, leather, cut=0.006)
        pane(2.82, 1.203, 0.008, 0.14, 0.017, brass)
        for side in (-1, 1):
            xx0 = x + 2.45 * cos(a) - side * 0.297 * sin(a)
            yy0 = y + 2.45 * sin(a) + side * 0.297 * cos(a)
            box(xx0, yy0, 0.809, 0.317, 0.069, 0.067, wood, 0.009, a)
            box(xx0 + 0.09 * cos(a), yy0 + 0.09 * sin(a), 0.687, 0.052, 0.059, 0.24, iron, 0.005, a)
            cyl(xx0 - 0.107 * cos(a), yy0 - 0.107 * sin(a), 0.846, 0.012, 0.008, brass, Z, 6)
        for j in range(8):
            xx0 = x + 1.995 * cos(a) - (j - 3.5) * 0.077 * sin(a)
            yy0 = y + 1.995 * sin(a) + (j - 3.5) * 0.077 * cos(a)
            box(xx0, yy0, 1.163, 0.14, 0.068, 0.013, black, 0, a)
            for k in range(2):
                box(
                    xx0 + (k - 0.5) * 0.064 * cos(a),
                    yy0 + (k - 0.5) * 0.064 * sin(a),
                    1.176,
                    0.051,
                    0.052,
                    0.022,
                    brass if k and j == 1 else rib if k else heavy,
                    0,
                    a,
                )
        for off in (-0.283, 0.283):
            cyl(
                x + 2.134 * cos(a) - off * sin(a),
                y + 2.134 * sin(a) + off * cos(a),
                1.18,
                0.029,
                0.052,
                brass,
                Z,
                12,
            )
        turned_pad(station, 0, 2.456, 0.691, 0.519, 0.512, 0.133, leather)
        turned_pad(station, 0, 2.716, 1.007, 0.459, 0.123, 0.666, leather, True)
        # An anchored support spans both risers behind the operator's keys.
        pane(1.852, 0.231, 0.334, 0.663, 0.114, coal, edge=0.011, cut=0.043)
        pane(1.843, 0.672, 0.234, 0.628, 0.791, heavy, edge=0.012, cut=0.038)
        for t in (-0.243, 0.243):
            pane(1.963, 0.745, 0.022, 0.027, 0.491, iron, t)
            pane(1.946, 1.038, 0.315, 0.045, 0.067, coal, t)
        pane(1.942, 1.108, 0.474, 0.873, 0.104, plate, edge=0.013, cut=0.046)
        pane(2.178, 1.112, 0.011, 0.748, 0.026, brass)
        pane(1.813, 1.333, 0.084, 0.69, 0.318, coal, edge=0.011, cut=0.017)
        for row in range(3):
            pane(1.767, 1.298 + row * 0.034, 0.016, 0.396, 0.011, iron)
        pane(1.869, 1.341, 0.039, 0.625, 0.244, black, cut=0.01)
        pane(1.893, 1.341, 0.016, 0.591, 0.216, glass)
        for k in range(7):
            h = 0.024 + 0.088 * (0.5 + 0.5 * sin(0.67 * i + 1.59 * k))
            pane(1.904, 1.264 + h * 0.5, 0.008, 0.035, h, amber if k == i % 7 else sea, 0.098 - k * 0.057)
        pane(1.905, 1.412, 0.009, 0.513, 0.009, teal)
        for k in range(3):
            pane(1.907, 1.283 + k * 0.033, 0.01, 0.071, 0.013, cold if k == 2 else iron, 0.206)
    for s in [-1, 1]:
        xx = x + s * 2.044
        for k in range(4):
            if s < 0 and k < 3:
                continue
            box(xx + (k - 1.5) * 0.885, y + 3.874, 0.486, 0.846, 0.551, 0.949, heavy)
            box(xx + (k - 1.5) * 0.885, y + 3.893, 1.568, 0.86, 0.263, 0.888, iron)
            xk = xx + (k - 1.5) * 0.885
            box(xk, y + 3.746, 1.553, 0.769, 0.081, 0.734, glass)
            box(xk, y + 3.701, 1.839, 0.646, 0.025, 0.019, teal)
            for r0 in range(7):
                height = 1.751 - r0 * 0.068
                width = 0.133 + 0.203 * (0.5 + 0.5 * cos(r0 * 6.219 + k + 0.41 * r0))
                box(xk - 0.29 + 0.5 * width, y + 3.696, height, width, 0.022, 0.011, sea)
                box(xk + 0.225, y + 3.696, height, 0.121, 0.022, 0.009, amber if r0 == k else cold)
            for level in (0.294, 0.688):
                box(xk, y + 3.591, level, 0.743, 0.057, 0.327, iron, 0.009)
                box(xk, y + 3.556, level + 0.039, 0.233, 0.035, 0.027, brass)
        lamp(xx, y + 2.977, 2.149, "ffb24a", 27, 0.426)
    for k in range(8):
        a = tau * k / 8 + pi / 8
        lamp(x + 2.223 * cos(a), y + 2.223 * sin(a), 2.195, "ffc674", 11, 0.351)
    lamp(x, y, 1.421, "6fdfff", 27, 0.443)


def airlock(link):
    global part
    a, b = link["a"], link["b"]
    use(a, b)
    v0 = V(link["start"])
    v1 = V(link["end"])
    mid = (v0 + v1) * 0.5
    direction = v1 - v0
    gap = direction.length
    angle = math.atan2(direction.y, direction.x) - pi * 0.5

    def point(u, v):
        return local(*mid, angle, u, v)

    part = "Frame"
    box(*mid, -0.326, 1.602, gap + 0.29, 0.682, heavy, 0.031, angle)
    box(*mid, -0.707, 1.301, gap + 0.315, 0.155, iron, 0.018, angle)
    for side in [-1, 1]:
        box(*point(side * 0.728, 0), 0.185, 0.128, gap + 0.259, 0.916, coal, 0.012, angle)
        box(*point(side * 0.724, 0), 0.591, 0.169, gap + 0.173, 0.114, plate, 0.012, angle)
        for dd in [-1, 1]:
            box(
                *point(side * 0.711, (gap / 2 - 0.059) * dd), 0.245, 0.216, 0.201, 1.166, iron, 0.011, angle
            )
            box(*point(side * 0.553, (gap / 2 + 0.021) * dd), 0.082, 0.16, 0.38, 0.047, brass, 0, angle)
    n = max(1, round(gap / 0.257))
    for j in range(n):
        z = (j + 0.5) * gap / n - gap * 0.5
        box(*point(0, z), 0.035, 1.345, gap / n - 0.02, 0.052, plate, 0.004, angle)
        for ss in [-1, 1]:
            box(*point(ss * 0.499, z), 0.067, 0.107, 0.079, 0.018, gold, 0, angle)
    for end in [-1, 1]:
        box(*point(0, (gap / 2 + 0.125) * end), 0.055, 1.217, 0.297, 0.044, heavy, 0, angle)
    # Only one pressure gate per link, shared by both rooms.
    door(*mid, angle, 1.151, 1.89)
    part = "Roof"
    box(*mid, 2.287, 1.637, gap + 0.193, 0.112, plate, 0.046, angle)
    for ss in [-1, 1]:
        box(*point(ss * 0.732, 0), 1.383, 0.095, gap + 0.067, 1.586, heavy, 0, angle)
    for j in range(n):
        box(*point(0, (j + 0.5) * gap / n - gap * 0.5), 2.359, 1.694, 0.128, 0.088, iron, 0, angle)
    part = "Frame"


def booster(x, y, z, r):
    global part
    part = "Frame"
    # Petal-free magnetic exhaust throat, recessed behind the heat shield.
    lathe(
        (x, y, z),
        X,
        [
            (0, r * 0.99),
            (0.124, r * 1.032),
            (0.493, r * 1.052),
            (1.3, r * 0.968),
            (1.811, r * 0.876),
            (1.973, r * 0.911),
        ],
        coal,
        36,
        False,
    )
    lathe(
        (x, y, z),
        X,
        [
            (0.461, 0.442 * r),
            (0.26, 0.637 * r),
            (0.036, 0.766 * r),
            (-0.026, 0.891 * r),
            (-0.011, 0.982 * r),
        ],
        plate,
        32,
        False,
    )
    cyl(x + 0.411, y, z, 0.53 * r, 0.038, cold, X, 32)
    for pos, k in [(0.127, 1.059), (0.317, 1.079), (0.59, 1.086), (1.152, 1.051), (1.633, 0.949)]:
        lathe(
            (x, y, z),
            X,
            [
                (pos - 0.04, r * (k - 0.04)),
                (pos, r * k),
                (pos + 0.061, r * k),
                (pos + 0.113, r * (k - 0.061)),
            ],
            brass if pos == 0.59 else iron,
            28,
            False,
        )
    box(x + 2.03, y, z, 0.703, r * 1.801, r * 1.659, heavy, 0.041)
    for i in range(14):
        angle = tau * i / 14
        rod(
            (x + 0.081, y + cos(angle) * r * 1.031, z + sin(angle) * r * 1.031),
            (x + 1.798, y + cos(angle) * r * 0.994, z + sin(angle) * r * 0.994),
            0.039,
            plate if i % 3 else brass,
        )
    lamp(x - 0.199, y, z, "77d3ff", 9, 0.237)


sun((-7, -11, 8), 0.591, "ffe3c2")


def roof_equipment(number, x, y, w, d):
    # Each external housing corresponds to the equipment immediately below.
    # All pieces belong to the same detachable lid.
    if number == 24:
        for k in range(9):
            xx = x + (k - 4) * 0.777
            box(xx, y, 2.736, 0.191, 2.281, 0.126, coal, 0.014)
            box(xx, y, 2.871, 0.162, 2.265, 0.196, iron, 0.015)
            box(xx, y - 1.057, 2.972, 0.112, 0.167, 0.035, amber)
            for s in (-1, 1):
                socket_screw(xx, y + s * 0.893, 2.969, 0.024)
        return
    if number == 3:
        for j in range(8):
            a = tau * j / 8
            for sign in [-1, 1]:
                dz = a + sign * 0.128
                box(
                    x + 3.768 * cos(dz),
                    y + 3.768 * sin(dz),
                    2.794,
                    0.688,
                    0.216,
                    0.056,
                    gold if sign > 0 else plate,
                    0,
                    dz,
                )
        cyl(x, y, 3.319, 0.786, 0.157, blue, Z, 36)
        cyl(x, y, 3.431, 0.557, 0.104, port, Z, 36)
        for i in range(16):
            a = tau * i / 16
            socket_screw(x + 0.675 * cos(a), y + 0.675 * sin(a), 3.396, 0.037)
            box(x + 2.983 * cos(a), y + 2.983 * sin(a), 2.989, 0.639, 0.116, 0.086, brass if not i % 4 else iron, 0.011, a)
        return
    if number in [26, 8, 14]:
        for ss in [-1, 1]:
            xx = x + ss * 1.27
            cyl(xx, y, 2.761, 1.071, 0.176, coal, Z, 36)
            cyl(xx, y, 2.873, 0.991, 0.073, brass, Z, 36)
            lathe(
                (xx, y, 2.847),
                Z,
                [(0, 0.913), (0.311, 0.84), (0.474, 0.62), (0.58, 0.391), (0.617, 0.14)],
                port,
                40,
            )
            for j in range(6):
                a = tau * j / 6
                for k in (-1, 1):
                    socket_screw(xx + cos(a + k * 0.136) * 1.026, y + sin(a + k * 0.136) * 1.026, 2.849)
                chain(
                    [
                        (xx + cos(a) * r, y + sin(a) * r, 2.847 + h)
                        for h, r in [(0.053, 0.954), (0.328, 0.864), (0.491, 0.653), (0.627, 0.337)]
                    ],
                    0.049,
                    heavy,
                    6,
                )
            cyl(xx, y, 3.461, 0.399, 0.079, plate, Z, 28)
            cyl(xx, y, 3.509, 0.282, 0.021, iron, Z, 28)
            cyl(xx, y, 3.527, 0.073, 0.022, teal, Z, 14)
    elif number in [4, 5, 6, 7, 9]:
        for side in [-1, 1]:
            xx = x + side * 1.324
            box(xx, y, 2.755, 2.335, 2.41, 0.171, coal, 0.037, cut=0.105)
            radiator(xx, y, 2.303, 2.372, 2.833, 11)
        box(x, y, 2.835, 0.352, 2.423, 0.327, iron, 0.033)
        if number in [7, 9]:
            for dx, h in [(-0.645, 0.981), (-0.19, 1.903), (0.235, 1.316)]:
                cyl(x + dx, y, 3.122, 0.131, 0.512, plate, Z, 12)
                cyl(x + dx, y, 3.172 + h * 0.5, 0.032, h, brass, Z, 10)
                cyl(x + dx, y, 3.225 + h, 0.053, 0.089, amber, Z, 8)
        else:
            for ss in [-1, 1]:
                box(x + ss * 0.152, y, 3.046, 0.113, 1.879, 0.118, plate)
    elif number in [16, 15, 21]:
        for side in [-1, 1]:
            xx = x + side * 1.527
            box(xx, y, 2.779, 2.161, 2.936, 0.211, heavy, 0.042, cut=0.293)
            for i in range(3):
                xp = xx + (i - 1) * 0.601
                lathe(
                    (xp, y, 2.955),
                    Y,
                    [(-1.382, 0.162), (-1.187, 0.234), (1.187, 0.234), (1.382, 0.162)],
                    plate,
                    20,
                )
                for ss in [-1, 1]:
                    cyl(xp, y + ss * 0.864, 2.955, 0.242, 0.086, brass, Y, 20)
                    cyl(xp, y + ss * 0.952, 2.955, 0.237, 0.03, rubber, Y, 20)
                    cyl(xp, y + ss * 1.339, 2.955, 0.191, 0.058, rib, Y, 20)
                    box(xp, y + ss * 1.377, 2.995, 0.218, 0.032, 0.076, teal)
        if number == 15:
            for a in [0, pi * 0.5]:
                box(x, y, 2.915 + 0.022 * a, 0.971, 0.221, 0.071, red, 0, a)
    elif number in [18, 19, 20, 22, 23]:
        for side in [-1, 1]:
            xx = x + side * 1.263
            cyl(xx, y, 2.797, 1.126, 0.24, heavy, Z, 32)
            cyl(xx, y, 2.937, 1.031, 0.079, brass, Z, 32)
            cyl(xx, y, 3.007, 0.912, 0.095, coal, Z, 32)
            for i in range(12):
                a = tau * i / 12
                socket_screw(xx + 0.974 * cos(a), y + 0.974 * sin(a), 2.976, 0.031)
            for n in range(6):
                box(xx, y + (n - 2.5) * 0.269, 3.087, 1.56 - 0.146 * abs(n - 2.5), 0.132, 0.11, iron, 0.013)
            for ss in [-1, 1]:
                box(xx, y + ss * 1.456, 2.756, 1.929, 0.236, 0.112, gold)
                for m in range(6):
                    box(xx + (m - 2.5) * 0.29, y + ss * 1.456, 2.823, 0.123, 0.253, 0.022, coal, 0, 0.482)
    else:
        for ss in [-1, 1]:
            box(x, y + ss * 1.347, 2.749, w - 1.168, 0.369, 0.177, heavy, 0.012)
            for i in range(6):
                box(
                    x + (i - 2.5) * 0.864,
                    y + ss * 1.347,
                    2.857,
                    0.673,
                    0.201,
                    0.061,
                    port if number != 2 else sea,
                )
        for dx in [-1.671, 1.671]:
            pressure_lid(x + dx, y)
    for sign in [-1, 1]:
        for side in [-1, 1]:
            xx = x + sign * (w * 0.5 - 0.542)
            yy = y + side * (1.41 if number == 26 and sign == 1 else d * 0.5 - 0.656)
            box(xx, yy, 2.738, 0.413, 0.43, 0.189, heavy, 0.021)
            box(xx, yy, 2.837, 0.342, 0.245, 0.044, rubber, 0.008)
            box(xx, yy, 2.868, 0.198, 0.136, 0.037, warm if sign == -1 else teal, 0.006)
            for k in (-1, 1):
                socket_screw(xx+k*0.123, yy + side*0.166, 2.832, 0.019)


for item in plan["rooms"]:
    if not item.get("core"):
        shell_for(item)
for joint in plan["links"]:
    if not joint.get("builtIn"):
        airlock(joint)
for side in [-1, 1]:
    use(3, -9)
    booster(-24.089, 1.92 + side * 1.124, 0.429, 0.915)
    use(9)
    booster(-32.646, 1.92 + side * 1.164, 0.467, 1.091)
    use(18)
    booster(-32.639, 7.56 + side * 0.806, 0.482, 0.59)
    use(19)
    booster(-32.639, -3.72 + side * 0.806, 0.482, 0.59)
