"""Freight terraces, traffic control lantern, spine and orbital elevator hub."""

from math import sin, cos, tau

from terminal_detail import collector, freight_services
from terminal_ports import FREIGHT, interface
from terminal_retopo import lantern_pane
from terminal_parts import (
    BOTH,
    Z,
    block,
    bulkhead,
    conduit,
    exchanger,
    face,
    fasten,
    gallery,
    girder,
    jib,
    marker,
    member,
    roof_vent,
)
from shell_parts import loft, rectangle, stripe


def panorama(k, x, y, z, length, width, corner):
    """Angled bay windows on all eight faces of a traffic-control lantern."""
    profile = [
        (0, -1.09),
        (0.29, -0.887),
        (0.294, -0.659),
        (0.146, -0.59),
        (0.055, 0.47),
        (-0.086, 0.586),
        (-0.059, 0.887),
        (0.114, 0.995),
    ]
    loops = [
        [
            (u + x, v + y, z + h)
            for u, v in rectangle(-length / 2 + d, -width / 2 + d, length / 2 - d, width / 2 - d, corner)
        ]
        for d, h in profile
    ]
    loft(k, loops, "carbon", 0.026)
    bottom = rectangle(-length / 2, -width / 2, length / 2, width / 2, corner)
    for a, b in zip(bottom, bottom[1:] + bottom[:1]):
        du, dv = b[0] - a[0], b[1] - a[1]
        span = (du * du + dv * dv) ** 0.5
        normal = (dv / span, -du / span)

        def pos(t, off, h):
            return x + a[0] + du * t + normal[0] * off, y + a[1] + dv * t + normal[1] * off, z + h

        count = max(2, round(span / 0.487))
        # Inset the pane and rail ends 1.5 mm into each 40 mm mullion.
        for i in range(count):
            lo, hi = i / count + 0.0185 / span, (i + 1) / count - 0.0185 / span
            lantern_pane(k, pos, lo, hi, i)
            if i % 4 in (0, 3):
                member(k, pos(lo, 0.04, -0.161), pos((lo + hi) / 2, 0.04, -0.161), 0.038, "sheet")
            member(k, pos(i / count, 0.009, -0.551), pos(i / count, 0.115, 0.451), 0.04, "carbon")
        member(k, pos(0, 0.104, 0.444), pos(1, 0.104, 0.444), 0.062, "sheet")
        member(k, pos(0, -0.007, -0.201), pos(1, -0.007, -0.201), 0.052, "grout")
    block(k, x, y, z + 1.054, length + 0.334, width + 0.334, 0.263, "sheet", corner, 0.057)
    block(k, x, y, z + 1.211, length - 0.37, width - 0.37, 0.195, "cold", corner, 0.027)
    block(k, x, y, z - 1.224, length + 0.174, width + 0.174, 0.321, "iron", corner, 0.044)


def antenna(k, x, y, z, height):
    k.cyl((x, y, z + 0.285), 0.438, 0.68, "iron", Z, 12, r2=0.212)
    k.cyl((x, y, z + height / 2), 0.097, height, "rib", Z, 10, r2=0.046)
    for i in range(3):
        k.cyl((x, y, z + 0.633 + i * 0.172), 0.241 - i * 0.033, 0.091, "carbon", Z, 10)
    k.cyl((x, y, z + height), 0.072, 0.184, "room", Z, 8)


def traffic_control(k):
    x, y = -10.604, -8.989
    block(k, x, y, 1.412, 4.397, 4.265, 2.898, "iron", 0.724, 0.071)
    block(k, x, y, 2.903, 5.237, 4.424, 0.626, "cold", 0.698, 0.054)
    panorama(k, x, y, 4.319, 4.964, 4.611, 0.798)
    for i in (-1, 1):
        member(k, (x + 0.918, y + i * 1.714, 1.174), (x + 2.424, y + i * 1.714, 2.931), 0.282, "rib")
        jib(k, x + 2.741, y + i * 1.472, 3.217)
    roof_vent(k, x + 0.536, y, 5.578, 1.934, 2.625)
    antenna(k, x - 1.428, y - 0.78, 5.532, 2.891)
    antenna(k, x - 1.434, y + 0.054, 5.553, 1.887)
    k.cyl((x - 1.24, y + 1.134, 5.814), 0.484, 0.358, "iron", Z, 20)
    k.ball((x - 1.24, y + 1.134, 5.958), (0.473, 0.473, 0.391), "rib", n=16, rings=6)


def freight(k):
    # Recess the full freight pressure wall behind the three closed leaves.
    # The outer skin at x=-19.128 and the fixed cargo deck remain in place.
    block(k, -13.82, -14.896, -1.131, 10.616, 14.727, 6.606, "carbon", 1.295, 0.1)
    block(k, -13.225, -15.366, 2.352, 9.516, 12.705, 0.884, "iron", 0.968, 0.089)
    for y in (-12.49, -17.806):
        block(k, -13.174, y, 2.951, 8.384, 5.192, 0.458, "cold", 0.615, 0.053)
        roof_vent(k, -13.803, y + 0.618, 3.174, 4.531, 2.39)
        for s in BOTH:
            block(k, -10.859, y + s * 1.884, 3.084, 2.136, 0.36, 0.338, "ochre", 0.089)
    gallery(k, -8.321, -14.748, 1.125, 12.892, 20, 3, 0.708)
    face(k, -8.493, -14.806, -1.527, 12.861, 3.683, 0.324, "grout", 0.238)
    face(k, -8.201, -14.806, 0.427, 12.843, 0.154, 0.354, "carbon")
    for y, z in FREIGHT:
        interface(k, y, z)
        for side in BOTH:
            u = y + 1.824 * side
            face(k, -7.791, u, -1.685, 0.346, 3.871, 0.783, "iron", 0.094)
            face(k, -7.731, u, -1.872, 0.16, 2.639, 0.19, "ochre", 0.038)
            fasten(k, -7.739, u, -1.574, 0.083)
    block(k, -13.27, -14.239, -6.447, 9.59, 14.563, 4.132, "grout", 0.799, 0.084)
    for y in (-19.27, -14.99, -10.637):
        bulkhead(k, -8.362, y, -6.799, 4.243, 3.227, "cold", 0.311)
        exchanger(k, -8.26, y, -6.748, 2.745, 1.786, 7)
    girder(k, -11.29, -20.133, -6.734, -9.471, 1.736, 5)


def apron_wing(k):
    # Four cast landings above the return pipe trench. Their forward edge
    # stops short of the shuttle path even when the berth is seen from astern.
    hull = [
        (-14.69, -22.01),
        (-6.429, -22.01),
        (-4.939, -20.52),
        (-4.939, -11.841),
        (-6.981, -9.91),
        (-11.775, -9.91),
        (-14.69, -12.336),
    ]
    k.panel(hull, -4.983, -3.419, "iron", bevel=0.08)
    for i in range(4):
        y = -19.614 + i * 2.329
        block(k, -6.822, y, -3.334, 3.564, 2.277, 0.176, "sheet" if i == 2 else "cold", 0.157, 0.027)
        block(k, -5.268, y, -3.201, 0.158, 2.024, 0.095, "grout", 0.026)
        block(k, -5.266, y, -3.148, 0.063, 1.131, 0.042, "room", 0.017)
        face(k, -4.775, y, -4.186, 2.185, 0.961, 0.364, "carbon", 0.142, 0.034)
        marker(k, -4.728, y, -4.115, "ice", 0.752)
        member(k, (-8.926, y, -7.751), (-5.146, y, -4.78), 0.46, "sheet")
    for i in range(5):
        y = -20.787 + i * 2.329
        block(k, -7.326, y, -3.287, 2.137, 0.147, 0.222, "grout", 0.037)
    for band in (-0.251, 0.277):
        poly = stripe(rectangle(-7.911, -15.816, -5.618, -12.111, 0.121), band, 0.256, 0.493)
        if poly:
            k.panel(poly, -3.246, -3.241, "ochre")
    conduit(k, -7.178, -20.48, -9.972, -5.111, 0.327, "rust")
    conduit(k, -7.827, -20.51, -9.96, -5.237, 0.413, "iron")


def drum(k, x, y):
    """Service annulus. Arcs run out into slender, asymmetrical radiator vanes."""
    for level in (2.571, 5.476, 7.216):
        k.cyl((x, y, level), 2.738, 0.927, "grout", n=36)
        for dz in (-0.364, 0.301):
            k.cyl((x, y, level + dz), 2.881, 0.089, "iron", n=36)
        for i in range(36):
            t = (i + 0.5) * tau / 36
            u, v = x + 2.743 * cos(t), y + 2.743 * sin(t)
            on = (i + round(10 * level)) % 13
            k.box((u, v, level), (0.118, 0.445, 0.495), "cold" if on >= 5 else "tint", rot=(0, 0, t))
            if on in (0, 1, 2, 4):
                k.box(
                    (u + 0.058 * cos(t), v + 0.058 * sin(t), level - 0.057),
                    (0.022, 0.322, 0.063),
                    "room" if on != 4 else "ice",
                    rot=(0, 0, t),
                )
            elif on in (5, 8, 12):
                k.box(
                    (u + 0.066 * cos(t), v + 0.066 * sin(t), level - 0.067),
                    (0.087, 0.136, 0.79),
                    "iron",
                    rot=(0, 0, t),
                )


def elevator(k):
    x, y = -15.791, 4.942
    k.cyl((x, y, -0.433), 2.401, 17.96, "carbon", Z, 24)
    for j in range(16):
        t = tau * j / 16
        p = (x + 2.411 * cos(t), y + 2.411 * sin(t), -0.063)
        k.box(p, (0.177, 0.249, 17.33), "iron", 0.019, rot=(0, 0, t), segments=1)
    for z in (-8.373, -6.116, -1.246, 3.866, 7.841):
        k.lathe(
            (x, y, z),
            Z,
            [
                (-0.392, 2.408),
                (-0.163, 2.877),
                (0.115, 2.877),
                (0.206, 2.782),
                (0.294, 2.44),
                (0.294, 2.32),
                (-0.392, 2.32),
            ],
            "iron",
            n=36,
            closed=True,
        )
        k.cyl((x, y, z - 0.019), 2.901, 0.064, "grout", n=36)
    drum(k, x, y)
    for i in range(12):
        t = tau * i / 12
        for dz in (-0.051, 0.084):
            p = (x + 2.887 * cos(t), y + 2.887 * sin(t), 3.85 + dz)
            k.box(p, (0.046, 0.193, 0.032), "room" if i % 3 else "ice", rot=(0, 0, t))
    # A recessed cap and off-axis antennae break up the outline of the top bearing.
    k.cyl((x, y, 8.607), 2.532, 0.288, "iron", Z, 36, r2=2.27)
    k.cyl((x, y, 8.841), 1.89, 0.313, "tint", Z, 32)
    k.cyl((x, y, 9.149), 1.69, 0.523, "cold", Z, 24, r2=1.374)
    k.cyl((x, y, 9.42), 1.451, 0.136, "sheet", Z, 24)
    k.cyl((x, y, 9.516), 1.213, 0.071, "grout", Z, 24)
    antenna(k, x - 0.736, y + 0.319, 9.52, 2.436)
    antenna(k, x + 0.37, y - 0.509, 9.509, 1.569)
    for i in range(8):
        t = (i + 0.28) * tau / 8
        a, b = cos(t), sin(t)
        member(k, (x + 1.16 * a, y + 1.16 * b, 9.433), (x + 2.722 * a, y + 2.722 * b, 7.763), 0.075, "rib")
        k.cyl((x + 2.544 * a, y + 2.544 * b, 6.33), 0.079, 2.866, "oil", Z, 8)


def forewing(k):
    block(k, -13.214, 4.839, 0.522, 5.76, 4.713, 6.099, "cold", 0.615, 0.084)
    block(k, -11.051, 4.538, 2.779, 3.521, 4.442, 0.617, "iron", 0.341, 0.045)
    gallery(k, -10.243, 4.886, 1.653, 4.483, 7, 9, 0.839)
    bulkhead(k, -10.217, 4.847, -0.769, 4.477, 2.769, "iron", 0.148)
    exchanger(k, -10.018, 4.858, -0.687, 2.17, 1.632)
    girder(k, -9.795, 2.213, 7.535, -2.773, 1.634, 3)
    block(k, -14.728, 6.566, -4.775, 8.999, 4.084, 3.267, "iron", 0.78, 0.061)
    gallery(k, -10.205, 6.519, -4.169, 3.553, 6, 4, 0.579)
    for y in (3.322, 6.443):
        marker(k, -9.641, y, 2.811, "ice")
    # High industrial utility wing stepping away into space.
    girder(k, -17.866, 6.436, 18.394, -3.087, 2.569, 5)
    for dz, mat in ((-0.604, "iron"), (0.063, "rust"), (0.655, "cold")):
        conduit(k, -17.671, 6.293, 17.861, -3.13 + dz, 0.23, mat)
    block(k, -18.335, 18.772, -2.328, 5.231, 5.827, 7.146, "carbon", 0.86, 0.061)
    for z in (-4.562, -2.935, -0.688):
        block(k, -18.3, 18.721, z, 5.792, 6.041, 0.514, "sheet", 0.674, 0.072)
    gallery(k, -15.664, 18.876, -1.767, 4.799, 7, 12, 0.578)
    for y in (17.664, 19.808):
        exchanger(k, -15.58, y, -3.778, 1.761, 1.045, 6)
    roof_vent(k, -18.446, 18.571, 1.177, 3.949, 3.56)
    antenna(k, -18.28, 17.015, 1.107, 1.911)
    for y in (16.598, 18.788, 20.945):
        bulkhead(k, -15.56, y, 0.232, 1.746, 1.042, "iron", 0.16, True)
        face(k, -15.504, y, 0.243, 1.219, 0.551, 0.135, "carbon", 0.087)
        for j in range(3):
            face(k, -15.437, y, 0.099 + 0.138 * j, 1.084, 0.066, 0.126, "sheet")
    # Pallet deck crossing the pressure boundary to the forward tower.
    for i in range(5):
        y = 7.932 + 1.87 * i
        block(k, -15.734, y, -1.555, 3.487, 1.833, 0.13, "cold" if i % 2 else "iron", 0.164, 0.017)
        block(k, -14.195, y, -1.492, 0.193, 1.331, 0.079, "grout")
        if i % 2:
            block(k, -14.191, y, -1.445, 0.104, 0.888, 0.034, "room")
    for i in range(6):
        y = 7.06 + i * 1.819
        block(k, -13.858, y, -1.073, 0.156, 0.147, 1.196, "sheet")
        block(k, -13.862, y, -0.477, 0.22, 0.203, 0.144, "ochre")
    for z in (-0.466, -0.789):
        k.rod((-13.864, 7.05, z), (-13.864, 16.216, z), 0.054, "rib", 8)
    # Lifting car, its paired rails and four captive bogies.
    for side in BOTH:
        block(k, -15.831 + side * 0.904, 11.723, -1.449, 0.094, 9.56, 0.14, "rib")
    block(k, -15.831, 12.917, -1.103, 2.167, 2.891, 0.467, "iron", 0.304, 0.051)
    block(k, -15.831, 12.917, -0.314, 1.954, 2.548, 1.187, "cold", 0.212, 0.036)
    for y in (12.138, 13.681):
        block(k, -15.831, y, -0.387, 2.001, 0.156, 1.394, "rust", 0.033)
        for s in BOTH:
            block(k, -15.831 + s * 0.923, y, -1.274, 0.421, 0.358, 0.511, "grout", 0.049)
    face(k, -14.814, 12.917, -0.249, 0.941, 0.513, 0.147, "iron", 0.078)
    marker(k, -14.733, 12.914, -0.219, "room", 0.416)


def transit_drum(k):
    girder(k, -14.163, 6.377, 16.872, -2.706, 1.619, 5)
    for i in range(4):
        u = 7.81 + 2.286 * i
        member(k, (-17.286, u, -4.051), (-13.746, u, -2.078), 0.247, "rib")
    for z in (-3.694, -1.698):
        block(k, -15.914, 11.853, z, 4.317, 9.874, 0.242, "iron", 0.157, 0.031)
    for y in (10.665, 13.531, 15.779):
        marker(k, -13.522, y, -1.703, "room", 0.664)


def service_walk(k):
    # The permanent cargo deck stops below the three docking envelopes.
    for i in range(5):
        y = -20.174 + i * 2.102
        block(k, -5.036, y, -3.146, 0.131, 0.152, 0.682, "sheet")
        face(k, -4.901, y, -2.864, 0.254, 0.178, 0.231, "ochre", 0.037)
        face(k, -4.872, y, -2.841, 0.157, 0.063, 0.061, "room")
    for z in (-2.891, -3.103):
        k.rod((-5.037, -20.21, z), (-5.037, -11.756, z), 0.061, "rib", n=8)
    for y, z in FREIGHT:
        marker(k, -7.85, y, z + 1.817, "room", 0.968)
    # Stow the three existing crates between port axes, clear of their seals.
    for y in (-16.863, -15.768, -12.131):
        block(k, -6.084, y, -3.239, 1.193, 0.973, 0.154, "grout", 0.078)
        block(k, -6.084, y, -2.779, 1.164, 0.998, 0.863, "cold", 0.122, 0.023)
        block(k, -6.084, y, -2.345, 1.207, 1.035, 0.174, "rib", 0.106, 0.013)
        for s in BOTH:
            block(k, -6.084, y + s * 0.276, -2.712, 1.239, 0.09, 0.969, "rust", 0.019)
        face(k, -5.479, y, -2.732, 0.353, 0.146, 0.061, "grout", 0.031)
    block(k, -8.129, -14.462, -5.774, 1.311, 10.481, 0.267, "carbon", 0.093, 0.017)
    girder(k, -7.355, -19.664, -10.488, -6.623, 1.474, 4)
    for y in (-17.65, -13.73, -9.966):
        jib(k, -7.878, y, 1.849)


def build(k):
    k.group("G01_Aft")
    freight(k)
    traffic_control(k)
    apron_wing(k)
    service_walk(k)
    freight_services(k)
    k.group("G01_Tower")
    elevator(k)
    forewing(k)
    transit_drum(k)
    collector(k)
