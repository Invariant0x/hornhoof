# Detailed central rooms. All socket breakpoints are measured from the
# same coordinates as the outer ring. At most one node owns a door.
def socket_wall(module, peer, a, b, side, height, top=2.49):
    link = next(i for i in plan["links"] if {i["a"], i["b"]} == {module, peer})
    port = V(link["start" if link["a"] == module else "end"])
    line = V(b) - V(a)
    center = V(a) + line * (port - V(a)).dot(line) / line.length_squared
    gap = line.normalized() * 0.754
    use(module if peer != 24 else SPINE)
    for p, q in [(V(a), center - gap), (center + gap, V(b))]:
        if (q - p).length > 0.136:
            wall(p, q, side, height, top)
    use(module if peer != 24 else SPINE, -peer)
    wall(center - gap, center + gap, side, height, top, outer=(module, peer) != (1, 2))
    use(module)


# The lower service spine is an integral part of the flight deck.
use(1)
recipe("pilothouse.py")
box(0.79, PILOT_AXIS, -0.114, 1.487, 4.441, 0.271, heavy, 0.023)
box(0.798, PILOT_AXIS, 0.029, 0.362, 4.204, 0.049, iron, 0.007)
room(-1.741, PILOT_STARBOARD, 0.79, PILOT_PORT, 0.241)
wall((-1.741, PILOT_STARBOARD), (0.79, PILOT_STARBOARD), "South", PILOT_SILL, PILOT_HEADER, outer=False)
# Fixed transverse bulkhead: the header and jambs never cross the aperture.
wall((-1.742, -1.285), (-1.742, -4.509), "Bow", 0.44, 2.31, False, False)
use(1, -10)
wall((-1.742, PILOT_PORT), (-1.742, -1.285), "Bow", 0.561, 2.31, False, False)
use(1, -SPINE)
# The old cap flared out 244 mm into the gallery. The three new panels
# follow the same rail as the cockpit, with seams at the actual doorway.
for a, b in [(2.18, 1.624), (1.624, 0.144), (0.144, -1.266)]:
    wall((a, PILOT_PORT), (b, PILOT_PORT), "North", PILOT_SILL, PILOT_HEADER)
# Recess the inside of the last corner so the 1–10 opening stays clear.
box(-1.5035, 0.004, 0.014, 0.475, 0.237, 1.184, heavy, 0.009)
part = "North"
box(-1.5035, 0.004, 1.518, 0.475, 0.237, 1.844, iron, 0.009)
box(-1.5035, 0.0465, PILOT_HEADER, 0.475, 0.306, 0.113, plate, 0.008)
part = "Frame"
# The left assembly socket is still Y=+0.190. Bridge its 241 mm recess
# at sole height, below the shader's aperture threshold.
box(0.884, 0.035, -0.026, 1.48, 0.358, 0.112, iron, 0.004)

# Service plates are part of the removable wall, including its camera cut.
# Keep the aisle clear when the adjoining gallery is still absent.
part = "North"
wall_code = wall_direction(pi)


def panel_y(old):
    return PILOT_PORT + old - 0.193


with close_surface(0.9):
    for bay, x in enumerate([-0.561, 0.884]):
        box(x, panel_y(-0.046), 1.44, 1.055, 0.063, 1.293, coal, 0.021)
        box(x, panel_y(-0.085), 1.428, 0.978, 0.045, 1.181, iron, 0.022)
        box(x, panel_y(-0.112), 1.882, 0.852, 0.02, 0.119, black, 0.006)
        box(x, panel_y(-0.13), 1.889, 0.758, 0.029, 0.042, amber, 0.004)
        for side in [-1, 1]:
            for z in [0.907, 1.96]:
                cyl(x + side * 0.439, panel_y(-0.121), z, 0.024, 0.033, rib, Y, 6)
        if bay == 0:
            box(x, panel_y(-0.117), 1.428, 0.766, 0.043, 0.519, coal, 0.011)
            for i in range(7):
                box(x, panel_y(-0.155), 1.234 + i * 0.065, 0.722, 0.042, 0.027, plate, 0.004)
            for side in [-1, 1]:
                box(x + 0.314 * side, panel_y(-0.124), 1.038, 0.122, 0.028, 0.051, brass, 0.004)
        else:
            for side in [-1, 1]:
                u = x + side * 0.201
                box(u, panel_y(-0.121), 1.38, 0.391, 0.057, 0.814, heavy, 0.012)
                box(u, panel_y(-0.154), 1.389, 0.34, 0.022, 0.747, plate, 0.011)
                box(u, panel_y(-0.17), 1.646, 0.162, 0.009, 0.071, coal, 0.003)
                box(u, panel_y(-0.181), 1.646, 0.116, 0.013, 0.035, rib, 0.003)
                rod(
                    (u - side * 0.112, panel_y(-0.194), 1.223),
                    (u - side * 0.112, panel_y(-0.194), 1.414),
                    0.017,
                    brass,
                    10,
                )
                for z in [1.223, 1.414]:
                    cyl(u - side * 0.112, panel_y(-0.178), z, 0.019, 0.042, brass, Y, 10)
        area(x, panel_y(-0.252), 1.934, 0.649, 3.6, "ffd798", (x, panel_y(-0.11), 1.456), 0.079)
wall_code = 0
part = "Frame"
area(-0.323, -1.066, 2.264, 1.812, 22, "ffd1a2", (-0.209, -0.09, 0.967), 0.497)

use(10)
room(-8.82, -5.13, -1.741, 0.198, 0.667)
wall((-8.82, -4.26), (-7.89, -5.13), "South", 1.17)
wall((-7.89, -5.13), (-2.369, -5.13), "South", 0.55)
wall((-2.369, -5.13), (-1.71, -4.57), "South", 0.87)
wall((-1.745, 0.198), (-7.86, 0.198), "North", 0.54, 2.45)
wall((-7.86, 0.198), (-8.82, -0.637), "North", 0.84, 2.39)
wall((-8.82, -0.637), (-8.82, -4.26), "Aft", 1.201, 2.406)
armour((-8.872, -4.24), (-7.835, -5.105), 1.27, True)
armour((-2.457, -5.118), (-1.682, -4.589), 0.99)
armour((-7.812, 0.223), (-8.798, -0.607), 2.309, True)
door(-1.741, -0.551, pi * 0.5, 1.069, 1.796)

# A single continuous T junction. No partition projects into the lower doorway.
use(SPINE)
room(-0.819, 0.194, 1.326, 5.078, 0.135)
door(0.884, -1.105, 0, 1.123, 1.785)
wall((1.667, -1.068), (2.182, -0.049), "Bow", 0.652, 2.305, False, False)
wall((-1.741, 0.186), (-0.812, 0.186), "North", 0.57, 2.305, False, False)
wall((-0.812, 0.186), (0.103, -1.071), "North", 0.57, 2.306, False, False)
socket_wall(1, 24, (-0.819, 5.083), (-0.819, 0.217), "Aft", 0.447, 2.31)
use(SPINE)
wall((1.319, -0.082), (1.319, 3.276), "Bow", 0.523, 2.276)
wall((1.319, 4.765), (1.319, 5.166), "Bow", 0.523, 2.276)
for yy in [1.406, 3.854]:
    skirting(0.318, yy, 1.533, 0.14)
# A threshold covers a joint between disjoint floor plates.
box(0.258, 0.187, 0.047, 1.965, 0.369, 0.033, heavy, 0.004)
box(0.827, -0.017, 0.037, 0.914, 0.462, 0.021, iron, 0.007)
for j in range(10):
    box(-0.644 + 0.192 * j, 0.179, 0.057, 0.096, 0.29, 0.014, plate)
use(SPINE, -13)
wall((1.319, 3.276), (1.319, 4.765), "Bow", 0.496, 2.276, False, False)
use(SPINE, -17)
wall((1.326, 5.068), (-0.819, 5.068), "North", 0.57, 2.382)

# Machine bay, including its offset pressure passage.
use(17)
room(-7.067, 5.22, -0.555, 9.48, 0.583)
room(-0.555, 5.078, 1.321, 7.012, 0.118)
wall((1.325, 5.115), (1.325, 6.996), "Aft", 0.42, 2.311)
wall((1.322, 6.993), (-0.554, 6.993), "Aft", 0.42, 2.297)
door(0.165, 4.719, 0, 1.106, 1.771)
wall((-6.442, 5.222), (-0.691, 5.222), "South", 0.464)
wall((-0.571, 6.811), (-0.571, 9.433), "Bow", 0.545, 2.463)
socket_wall(17, 12, (-0.571, 9.433), (-5.81, 9.433), "North", 0.61, 2.463)
wall((-5.81, 9.433), (-7.067, 8.41), "Aft", 0.631, 2.454)
wall((-7.067, 8.41), (-7.067, 5.977), "Aft", 0.821)
wall((-7.067, 5.977), (-6.442, 5.222), "Aft", 0.805)
box(0.288, 5.079, 0.036, 1.797, 0.421, 0.026, heavy, 0.006)
box(-0.555, 6.117, 0.038, 0.433, 1.441, 0.033, iron, 0.004)

# The garden's only inner passage aligns with the local planting aisle.
use(13)
room(2.5, 2.886, 8.603, 7.247, 0.546)
room(1.326, 3.007, 2.5, 5.121, 0.096)
door(1.307, 4.004, -pi * 0.5, 1.12, 1.758)
wall((1.315, 3.057), (2.54, 3.057), "South", 0.289, 2.34)
wall((2.545, 5.079), (1.288, 5.079), "North", 0.524, 2.319)
wall((2.545, 3.075), (7.785, 2.891), "South", 0.123)
wall((7.785, 2.891), (8.603, 3.742), "South", 1.251)
socket_wall(13, 14, (8.603, 3.742), (8.603, 6.584), "Bow", 0.621, 2.457)
wall((8.603, 6.584), (7.867, 7.247), "North", 0.57)
wall((7.867, 7.247), (3.368, 7.247), "North", 0.57)
wall((3.368, 7.247), (2.492, 6.327), "Aft", 0.71)
wall((2.492, 6.327), (2.492, 4.995), "Aft", 0.713)
armour((7.685, 2.906), (8.603, 3.742), 1.837, True)
box(2.498, 4.126, 0.039, 0.462, 1.689, 0.031, iron, 0.008)


# Overlapping seam plates are recessed below the lid, not coplanar decals.
# Their neighbours may be removed; only the corresponding joint owns a seam.
def seal(x, y, w, d, h=2.354):
    global part
    part = "Roof"
    box(x, y, h, w, d, 0.124, iron, 0.011, cut=0.076)
    part = "Frame"
    box(x, y, -0.215 + (h - 2.35), w, d, 0.311, heavy, 0.031, cut=0.056)


use(1)
seal(0.785, PILOT_AXIS, 1.461, 4.492)
use(10)
seal(-1.745, -2.139, 1.416, 4.67, 2.384)
use(SPINE)
wall((2.179, -0.046), (1.318, -0.046), "North", 0.637, 2.311, False, False)
seal(0.253, 0.153, 2.078, 0.776, 2.322)
seal(1.208, -0.237, 1.579, 0.541, 2.343)
box(1.541, -0.149, -0.148, 1.053, 0.329, 0.314, heavy)
box(1.29, -0.127, 1.19, 0.121, 0.282, 2.367, heavy, 0.011)
box(1.35, -0.137, 2.381, 0.204, 0.341, 0.125, plate, 0.012)
# Bind the wall lights to the frame at both ends.
for x, y, dx in [(-0.666, 4.197, -0.105), (-0.639, 0.98, -0.131), (1.077, 0.443, 0.183)]:
    for h in [1.093, 1.57]:
        box(x + dx * 0.66, y, h, abs(dx) + 0.041, 0.116, 0.072, iron, 0.009)
use(13)
seal(1.296, 4.061, 0.652, 2.091, 2.372)
seal(2.517, 4.085, 0.94, 2.072)
use(17)
seal(-0.526, 6.172, 1.146, 1.728)
seal(0.391, 5.219, 1.821, 1.07, 2.318)
use(1)
# The waist of the passage has no internal divider. This sill follows
# the floor joint and does not protrude through either end of the hatch.
for xx in [0.433, 0.749, 1.07]:
    box(xx, -0.307, 0.064, 0.289, 0.412, 0.026, iron, 0.004)
