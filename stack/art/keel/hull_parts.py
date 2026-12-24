"""Serviceable exterior fittings. Coordinates in metres, measured from deck zero."""


def socket_screw(x, y, top, r=0.03):
    """A washer, a captive low-profile bolt and its dark recessed hex drive."""
    cyl(x, y, top + r * 0.11, r * 1.23, r * 0.32, coal, Z, 10)
    cyl(x, y, top + r * 0.39, r, r * 0.44, rib, Z, 6, r * 0.89)
    cyl(x, y, top + r * 0.62, r * 0.42, r * 0.08, black, Z, 6)


def pressure_lid(x, y):
    # The retaining ring sits proud of the armour. Its inner bore remains
    # open around the two leaves; no full cylinders share an exposed face.
    lathe((x, y, 2.645), Z, [(0, 0.655), (0.048, 0.713), (0.131, 0.713), (0.167, 0.667)], coal, 44)
    lathe(
        (x, y, 2.769),
        Z,
        [
            (0, 0.668), (0.027, 0.687), (0.074, 0.683), (0.111, 0.656),
            (0.111, 0.526), (0.091, 0.505), (0.017, 0.505), (0, 0.668),
        ],
        plate, 44, False,
    )
    cyl(x, y, 2.788, 0.698, 0.022, brass, Z, 44)
    cyl(x, y, 2.835, 0.5, 0.071, rubber, Z, 40)
    for sign in (-1, 1):
        points = [
            (x + sign * (0.011 + 0.459 * cos(t)), y + sign * 0.474 * sin(t))
            for t in [(i / 16 - 0.5) * pi for i in range(17)]
        ]
        prism(points, 2.879, 0.043, iron)
        box(x + sign * 0.263, y, 2.901, 0.151, 0.391, 0.018, heavy, cut=0.039)
        box(x + sign * 0.263, y, 2.912, 0.079, 0.292, 0.009, rubber, cut=0.017)
        for s in (-1, 1):
            box(x + sign * 0.263, y + s * 0.122, 2.926, 0.067, 0.045, 0.035, brass, 0.006)
        rod((x + sign * 0.263, y - 0.131, 2.943), (x + sign * 0.263, y + 0.131, 2.943), 0.017, rib, 12)
    for i in range(16):
        t = tau * i / 16
        bx, by = x + 0.599 * cos(t), y + 0.599 * sin(t)
        if i % 4:
            socket_screw(bx, by, 2.881, 0.034)
        else:
            box(bx, by, 2.905, 0.222, 0.153, 0.061, heavy, 0.012, t, 0.025)
            box(bx, by, 2.937, 0.061, 0.144, 0.009, paint, 0, t)
            for sign in (-1, 1):
                socket_screw(bx + sign * 0.073 * cos(t), by + sign * 0.073 * sin(t), 2.936, 0.017)


def radiator(x, y, width=1.28, height=1.37, level=2.659, count=8):
    """Angled slats and real cavities between them, with a seal at the base."""
    box(x, y, level + 0.017, width + 0.041, height + 0.041, 0.056, rubber, 0.009, cut=0.092)
    box(x, y, level + 0.058, width, height, 0.084, heavy, 0.016, cut=0.079)
    box(x, y, level + 0.101, width - 0.13, height - 0.127, 0.016, black, cut=0.047)
    pitch = (height - 0.201) / count
    for i in range(count):
        v = y + (i - (count - 1) * 0.5) * pitch
        cross = [
            (v - pitch * 0.345, level + 0.118),
            (v + pitch * 0.224, level + 0.176),
            (v + pitch * 0.373, level + 0.176),
            (v + pitch * 0.373, level + 0.156),
            (v - pitch * 0.316, level + 0.098),
        ]
        loft(
            [[(x + sign * (width * 0.5 - 0.088), dy, z) for dy, z in cross] for sign in (1, -1)],
            brass if i == 0 else iron,
        )
        box(x, v + 0.293 * pitch, level + 0.177, width - 0.22, 0.012, 0.005, rib)
    for sign in (-1, 1):
        u = x + sign * (width * 0.5 - 0.08)
        box(u, y, level + 0.138, 0.068, height - 0.117, 0.083, plate, 0.008)
        for s in (-1, 1):
            socket_screw(u, y + s * (height * 0.5 - 0.119), level + 0.179, 0.018)
        box(x, y + sign * (height * 0.5 - 0.068), level + 0.109, 0.316, 0.028, 0.021, paint)


def conduit_bundle(x0, x1, y, offset):
    for side in (-1, 1):
        v = y + side * offset
        for line, finish in [(-1, coal), (1, brass)]:
            cy = v + side * line * 0.094
            rod((x0, cy, 2.764), (x1, cy, 2.764), 0.073, finish, 16)
            for end, inward in [(x0, 1), (x1, -1)]:
                # Swaged connector with an insulating seal and a closed plug.
                for gap, radius, length, material in (
                    (-0.016, 0.086, 0.061, rubber),
                    (0.039, 0.107, 0.071, plate),
                    (0.132, 0.088, 0.13, heavy),
                    (0.218, 0.091, 0.046, rib),
                    (0.264, 0.078, 0.036, rubber),
                ):
                    cyl(end + inward * gap, cy, 2.764, radius, length, material, X, 14)
        count = max(1, round((x1 - x0) / 1.44))
        for i in range(count + 1):
            u = x0 + 0.337 + (x1 - x0 - 0.674) * i / count
            box(u, v, 2.722, 0.153, 0.404, 0.137, heavy, 0.021)
            box(u, v, 2.835, 0.097, 0.419, 0.064, plate, 0.009)
            for k in (-1, 1):
                socket_screw(u, v + k * 0.169, 2.868, 0.018)
            if i == 0 or i == count:
                box(u, v, 2.886, 0.281, 0.273, 0.091, heavy, 0.016, cut=0.043)
                box(u, v, 2.932, 0.225, 0.221, 0.042, rubber, 0.008, cut=0.041)
                box(u, v, 2.963, 0.157, 0.154, 0.026, amber if i == 0 else teal, 0.005, cut=0.025)
        # Short enamel identification bands interrupt the long copper run.
        if x1 - x0 > 2.5:
            for k in (0.302, 0.326):
                cyl(x0 + (x1 - x0) * k, v + side * 0.094, 2.764, 0.076, 0.054, plate, X, 16)


def machinery(x, y):
    pressure_lid(x, y)
    for side in (-1, 1):
        radiator(x + side * 1.42, y)


def bow_service(x, y):
    # Inspection ports ahead of the two intercoolers. There is clearance
    # between the lifting handles and the sloped outer belt.
    box(x, y, 2.675, 1.842, 1.389, 0.062, rubber, 0.01, cut=0.235)
    box(x, y, 2.728, 1.779, 1.353, 0.073, heavy, 0.011, cut=0.219)
    for s in (-1, 1):
        u = x + s * 0.383
        box(u, y, 2.772, 0.718, 1.106, 0.037, plate if s < 0 else iron, 0.009, cut=0.093)
        for v in (y - 0.47, y + 0.47):
            for sign in (-1, 1):
                socket_screw(u + sign * 0.236, v, 2.791, 0.022)
        box(u, y, 2.798, 0.442, 0.403, 0.026, coal, 0.004, cut=0.054)
        for i in range(5):
            box(u + (i - 2) * 0.07, y, 2.817, 0.026, 0.295, 0.022, rib)
        box(x, y + s * 0.614, 2.769, 0.405, 0.041, 0.012, paint)


def coaming(point, u, face, width, z, theta):
    # Paired edge fittings lock each external wall panel to the rail.
    for side in (-1, 1):
        at = u + side * width * 0.416
        box(*point(at, face, z), 0.081, 0.051, 0.167, plate, 0.011, theta)
        cyl(*point(at, face - 0.034, z), 0.023, 0.022, brass, (sin(theta), -cos(theta), 0), 6)
    box(*point(u, face, z), width * 0.384, 0.042, 0.098, coal, 0.007, theta)
    box(*point(u, face - 0.023, z), width * 0.227, 0.013, 0.025, rib, 0, theta)
