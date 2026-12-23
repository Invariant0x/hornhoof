use(10, -3)
part = "Frame"
# Three independent plasma bells, grouped to port, in the stern recess.
for i in range(3):
    y = -0.408 - 1.619 * i
    x = -10.179 - i * 0.061
    engine(x, y, 0.901, 0.574)
    box(-8.98, y, 0.842, 0.517, 1.398, 1.394, heavy, 0.104, cut=0.111)
    for sign in [-1, 1]:
        box(-9.121, y + sign * 0.636, 0.763, 0.321, 0.132, 1.147, plate, 0.016)
        for h in [0.278, 1.187]:
            cyl(-9.299, y + sign * 0.636, h, 0.052, 0.112, brass, X, 8)
    box(-9.006, y, 1.506, 0.642, 0.719, 0.164, plate, 0.026)
    box(-9.285, y, 1.576, 0.17, 0.524, 0.116, heavy, 0.015)
    for h in [-0.213, -0.406]:
        rod((-9.086, y - 0.72, h), (-9.086, y + 0.75, h), 0.079, coal)
use(1, -10)
for y in (PILOT_AXIS+1.167, PILOT_AXIS-1.167):
    engine(-3.236, y, 0.435, 0.494)
    box(-1.837, y, 0.435, 0.314, 1.161, 1.181, heavy, 0.066, cut=0.101)
use(17, -3)
for y in (6.493, 7.893):
    engine(-8.514, y, 0.564, 0.463)
    box(-7.24, y, 0.564, 0.46, 1.143, 1.139, heavy, 0.063, cut=0.094)
use(1, -2)
# One recessed docking collar and its supports.
with recessed_collar():
    hatch(2.627, -5.267, 0)
    for j in range(4):
        box(2.627, -4.856 - j * 0.118, 0.0, 1.423, 0.197, 1.17, coal if j % 2 else iron, 0.021)
    for s in [-1, 1]:
        x = 2.627 + 1.1 * s
        box(x, -4.956, -0.108, 0.254, 0.611, 0.697, iron, 0.038)
        cyl(x, -5.301, -0.052, 0.105, 1.136, plate, Z, 12)
        for h in [-0.572, 0.472]:
            stripe_box(x, -5.306, h, 0.346, 0.349, 0.27)
            bolt(x, -5.306, h + 0.142, 0.046)
use()
# Raked cut-outs and battered corner gussets.
for a, b, h in [
    ((-8.809, -1.206), (-7.825, 0.194), 2.441),
    ((2.581, 5.746), (3.51, 7.208), 2.439),
    ((7.367, 2.933), (8.519, 4.148), 2.41),
    ((-0.732, 4.147), (-0.572, 5.311), 2.21),
]:
    knee(a, b, h)
for x, y, L in [
    (-5.009, -5.164, 1.524),
    (0.112, -4.651, 1.337),
    (5.394, -4.646, 1.067),
    (-2.321, 5.195, 1.531),
]:
    for sign in [-1, 1]:
        beam((x + L * 0.459 * sign, y, 0.561), (x + L * 0.695 * sign, y, 0.968), 0.173, 0.212, heavy)
        box(x + L * 0.727 * sign, y, 0.972, 0.371, 0.422, 0.189, plate, 0.019)
    box(x, y, 0.966, L * 1.455, 0.271, 0.157, iron, 0.031)
    for k in range(2):
        box(x + (k - 0.5) * L * 0.739, y, 0.993, L * 0.739 - 0.028, 0.328, 0.156, heavy, 0.009)
use(17)
# Piping under the engine block.
for h in [0.37, 0.62, 0.85]:
    rod((-7.283, 5.899, h), (-7.283, 8.614, h), 0.099, iron)
    for y in [6.214, 7.001, 8.37]:
        cyl(-7.282, y, h, 0.134, 0.072, brass, Y, 10)
use()
# Dark metal over the two lower abutments; restrained reflected starlight on the plating.
sun((-9, -14, 3.5), 0.87, "f6c390")
sun((6, -7, 9), 0.37, "ffe1cc")
area(-8, -8, 4.1, 5, 138, "c2d8ff", (-6, -4, 0.2), 3)
area(10, -7, 5.1, 5, 160, "ffe1c9", (7, -3, 0.9), 2.8)
area(-10, 8, 4.86, 4.6, 126, "e7b88c", (-6.7, 7.9, 1.3), 3)
area(-8.17, -1.841, 3.61, 3.2, 54, "ffdaae", (-8.485, -2, 1.389), 1.9)
area(2.03, -7.7, 3, 4.23, 51, "bdcee8", (1.81, -4.6, 0.126), 2)
# Shared service conduits are part of the individual pressure lids.
part = "Roof"
use(SPINE)
for x, h in [(-0.373, 1.3), (0.202, 0.749), (0.622, 0.513)]:
    cyl(x, 1.401, 2.77, 0.152, 0.417, iron)
    cyl(x, 1.401, 2.913, 0.188, 0.084, brass)
    cyl(x, 1.401, 2.93 + h / 2, 0.036, h, plate)
    cyl(x, 1.401, 2.93 + h, 0.055, 0.07, amber)
use(10)
for i in range(3):
    yy = -0.487 - i * 1.55
    box(-8.93, yy, 1.974, 0.536, 1.394, 1.127, heavy, 0.05)
    box(-9.182, yy, 1.931, 0.198, 1.161, 0.564, iron, 0.015)
    for k in range(5):
        box(-9.297, yy, 1.74 + 0.095 * k, 0.093, 0.978, 0.046, black)
    box(-9.149, yy, 2.44, 0.27, 0.809, 0.079, amber)
    beam((-9.229, yy - 0.616, 2.183), (-8.483, yy - 0.616, 2.682), 0.198, 0.172, plate)
    for d in [-1, 1]:
        box(-9.26, yy + d * 0.674, 1.978, 0.207, 0.122, 0.913, plate, 0.012)
use(10)
part = "Interior"
use(10, -12)
with furnishing(3, "berth-table", (-5.063, -3.31), ("cup", "cupSouth", "cupEast", "cupWest")):
    dining(-5.063, -3.31, 1.916, 1.226)
    for a, b in [(-5.046, -2.117), (-5.938, -4.158), (-4.033, -3.47), (-6.287, -3.036)]:
        stool(a, b)
    for x, y in [(-5.641, -3.029), (-5.642, -3.473), (-5.156, -3.511), (-4.541, -3.291)]:
        mug(x, y, 0.944)
    thermos(-4.891, -3.635, 0.936)
    for i in range(12):
        xx = -4.91 + i * 0.039
        mat = blanket if i in (1, 2, 10) else leather
        box(xx, -3.872, 0.959, 0.039, 0.193, 0.02, mat)
        box(xx, -3.968 - 0.018 * sin(i * 1.91), 0.724, 0.039, 0.023, 0.45 + 0.025 * cos(i), mat)
use(10)
# Woven rug with two inset borders.
box(-5.277, -1.819, 0.057, 2.365, 1.054, 0.016, clay)
for k in range(3):
    for side in [-1, 1]:
        box(
            -5.277 + side * (1.13 - k * 0.083),
            -1.819,
            0.067,
            0.031,
            0.923 - k * 0.132,
            0.013,
            leather if k % 2 else brass,
        )
        box(
            -5.277,
            -1.819 + side * (0.475 - k * 0.073),
            0.071,
            2.31 - k * 0.157,
            0.034,
            0.013,
            leather if k % 2 else brass,
        )
for i in range(9):
    box(-6.153 + i * 0.209, -1.819, 0.074, 0.116, 0.116, 0.012, leather, 0, pi / 4)


# Paired double bunks and lockers.
bed(-6.713, -0.537)
bed(-4.346, -0.537)
# Hanging coat, reading lights and photographs on the end wall.
for side in [-1, 1]:
    rod((-5.515, -1.05, 1.817), (-5.515 + side * 0.144, -1.05, 1.742), 0.041, iron)
    rod((-5.515 + side * 0.125, -1.092, 1.68), (-5.515 + side * 0.175, -1.129, 1.065), 0.065, leather)
    box(-5.515 + side * 0.056, -1.139, 1.281, 0.105, 0.107, 0.897, wood, 0.024, side * 0.06)
for x, y in [(-7.669, -1.872), (-7.744, -3.746)]:
    use(10, -12 if y < -3 else 0)
    cargo(x, y, 0.047, 0.639)
use(10)
cargo(-7.67, -1.886, 0.684, 0.528)
for dx, h, r in [
    (-3.128, 1.091, 0.12),
    (-2.879, 1.126, -0.03),
    (-2.901, 1.523, 0.14),
    (-3.154, 1.593, -0.17),
]:
    box(dx, -0.081, h, 0.191, 0.028, 0.23, blanket, 0, r)
    box(dx, -0.106, h + 0.019, 0.155, 0.021, 0.16, leather, 0, r)
    box(dx, -0.119, h + 0.02, 0.049, 0.016, 0.097, black)
for x, y in [(-7.94, -1.316), (-2.82, -0.432)]:
    cyl(x, y, 1.758, 0.081, 0.153, warm)
    for h in [1.605, 1.898]:
        cyl(x, y, h, 0.121, 0.118, brass)
    lamp(x, y - 0.11, 1.722, "ffb756", 5.8, 0.15)

records_desk()
use(10, 12)
for x in [-6.713, -4.346]:
    single_berth(x, -4.483, 1)
box(-5.527, -4.474, 1.161, 0.074, 1.239, 2.232, iron, 0.015)
box(-5.528, -4.364, 2.282, 0.167, 1.348, 0.086, plate)
box(-5.517, -0.514, 1.179, 0.077, 1.097, 2.255, heavy, 0.015)
use(10)
lamp(-5.232, -3.55, 2.206, "ffbe76", 51, 0.486)
area(-4.754, -1.94, 2.8, 2.5, 24, "ffbd7e", (-5.208, -2.211, 0), 1.473)
area(-2.722, -3.18, 2.167, 0.73, 14, "ffaa52", (-2.321, -3.391, 0.83), 0.186)

use(1)
part = "Interior"
recipe("cabin_detail.py")
use(1, 11)
navigation_desk()
use(1, 12)
waypoint_table()

use(17)
# One large exposed drive, heat exchanger tubing, a repair bench and tool wall.
drive(-4.62, 7.118, 1.037)
for h in [1.556, 1.776]:
    chain(
        [
            (-5.764, 8.918, 0.694),
            (-5.764, 8.918, h - 0.206),
            (-5.512, 8.918, h),
            (-4.383, 8.918, h),
            (-4.212, 8.918, h + 0.162),
            (-4.212, 8.918, 2.291),
        ],
        0.106 if h > 1.7 else 0.061,
        brass,
    )
    for x in [-5.419, -4.886, -4.461]:
        cyl(x, 8.918, h, 0.134, 0.104, plate, X, 12)
for x in [-4.012, -3.664, -1.688, -1.389]:
    rod((x, 9.067, 0.531), (x, 9.067, 2.32), 0.069, coal)
    for h in [0.766, 1.412, 2.1]:
        cyl(x, 9.067, h, 0.089, 0.067, brass)
for i in range(7):
    for j in range(3):
        box(
            -4.841 + i * 0.151,
            9.016,
            1.318 + 0.174 * j,
            0.114,
            0.048,
            0.129,
            brass if rand() > 0.63 else coal,
        )
worklight(-3.407, 8.887, 2.138, 0.524, power=27)
worklight(-1.328, 8.441, 2.132, 0.426, power=21, a=-pi * 0.5)
cargo(-5.526, 8.363, 0.046, 0.746)
cargo(-4.499, 5.89, 0.045, 0.549)
for j in range(3):
    drawer(-1.206, 7.261 + j * 0.526, 0.043, 0.522, 0.731, 0.934, -pi / 2, plate)
    for k in range(3):
        vessel(
            -1.102 + 0.093 * cos(k),
            7.139 + j * 0.523 + 0.148 * k,
            1.004,
            0.487 + 0.227 * rand(),
            rng.choice([iron, brass, plate]),
        )
box(-1.24, 7.801, 0.989, 0.792, 1.693, 0.075, plate, 0.021)
for i in range(8):
    box(-0.873, 7.217 + i * 0.174, 1.465 + 0.067 * sin(i), 0.036, 0.036, 0.411, brass if i % 2 else plate)
    box(-0.888, 7.217 + i * 0.174, 1.318 + 0.067 * sin(i), 0.061, 0.071, 0.156, black)
# Mechanical pressure gauge bank and wire looms under the return pipes.
for i in range(2):
    x = -3.942 + 0.37 * i
    z = 1.138
    cyl(x, 8.919, z, 0.161, 0.169, coal, Y, 28)
    cyl(x, 8.83, z, 0.142, 0.029, brass, Y, 28)
    cyl(x, 8.811, z, 0.119, 0.013, chalk, Y, 28)
    for j in range(11):
        a = pi * (j / 8 - 0.125)
        box(x + 0.097 * cos(a), 8.8, z + 0.097 * sin(a), 0.013, 0.008, 0.01, red if j < 2 else black)
    rod((x, 8.795, z), (x + 0.064 * (-1 if i else 1), 8.795, z + 0.066), 0.007, black)
    cyl(x, 8.791, z, 0.014, 0.018, iron, Y, 12)
    chain(
        [(x, 8.959, z - 0.142), (x, 8.959, 0.624), (x - 0.11, 8.959, 0.517), (x - 0.092, 9.17, 0.518)],
        0.028,
        brass,
    )
for k in range(6):
    xx = -1.481
    yy = 7.284 + 0.083 * k
    box(xx, yy, 1.037, 0.171, 0.032, 0.022, plate, 0.004)
    cyl(xx - 0.051, yy, 1.041, 0.026, 0.027, timber, X, 10)
lamp(-1.402, 7.788, 1.797, "ffb76d", 13, 0.222)
skirting(-3.124, 6.035, 1.554, 0.228)
area(-3.825, 6.559, 2.953, 2.246, 46, "ffb362", (-3.478, 7.106, 0.15), 1.934)
use()
# Transfer hall and recessed door lamps. The arch shadows are part of the bake.
for x, y in [(-0.042, 4.238), (0.597, 1.302), (0.472, -1.896), (0.483, 5.926)]:
    lamp(x, y, 1.418, "ffac54", 32, 0.231)
for x, y in [(-0.666, 4.197), (-0.639, 0.98), (1.077, 0.443), (-1.346, -3.166)]:
    # The third cove is north of the cockpit even though its centre lies
    # just shy of the automatic spine threshold. Its bracket is in 27.
    use(SPINE if y>0 else 1)
    cyl(x, y, 1.366, 0.102, 0.542, plate, Z, 10)
    cyl(x, y, 1.343, 0.119, 0.059, amber)
    for z in [1.094, 1.579]:
        cyl(x, y, z, 0.128, 0.076, brass)
        if y<0:
            box(-1.506,y,z,.245,.085,.048,heavy,.005)
use()
area(-0.213, -2.866, 2.13, 2.14, 47, "ffc576", (-0.184, -2.497, 0.097), 1.79)
use(13)
# Botanical deck. Every leaf is a folded patch on an individual stem.
greenhouse(4.639, 6.426, 2.111, 1.777)
greenhouse(6.772, 6.385, 2.111, 2.094)
greenhouse(4.552, 5.502, 1.715, 1.522)
greenhouse(6.723, 5.565, 1.788, 2.254)
tray(6.533, 3.693, 0.551, 2.418, 0.799, 0.661, 3)
tray(4.359, 3.678, 0.368, 1.199, 0.746, 0.387, 2)
for x, y, w in [(3.142, 3.484, 0.483), (5.149, 3.451, 0.411), (3.532, 3.931, 0.322)]:
    box(x, y, 0.268, w, w, 0.419, plate, 0.02)
    box(x, y, 0.467, w + 0.03, w + 0.034, 0.068, iron)
    sprig(x, y, 0.484, w * 0.521, 9)
for x, y, h in [(2.95, 5.758, 1.38), (3.327, 5.981, 1.114), (8.085, 5.926, 1.168)]:
    cyl(x, y, h * 0.517, 0.166, h, plate, Z, 12)
    for dz in [h * 0.796, 0.217]:
        cyl(x, y, dz, 0.187, 0.092, iron)
    cyl(x, y, h + 0.041, 0.118, 0.069, brass)
    cyl(x, y, h + 0.116, 0.048, 0.118, iron)
worklight(8.133, 4.526, 2.067, 0.442, power=10, a=-pi / 2)
use()
for x, y, h in [(-2.911, -0.408, 2.238), (3.619, 6.123, 2.18), (7.992, 6.282, 2.092)]:
    for j in range(5):
        sprig(x + 0.156 * sin(j * 1.18), y + 0.075 * cos(j), h - 0.117 * j, 0.261, 8)
    lamp(x - 0.184, y - 0.244, h - 0.415, "ffcf6c", 7.72, 0.139)
area(5.56, 4.061, 2.956, 3.7, 36, "ffc979", (5.97, 3.819, 0.541), 0.914)
lamp(6.037, 4.321, 1.764, "ffe69d", 14, 0.33)


use()
# Sloping collision guards with worn stripes. Labels and scuffs are attached
# directly to each local face; their size does not grow with camera distance.
part = "Frame"
use(1)
use(17)
# Stern shoulder of the drive bay and forward chamfer of the observation garden.
guard(
    (-7.222, 8.906, 0.831),
    (-6.987, 9.736, 0.909),
    (-5.353, 9.588, 2.45),
    (-5.573, 8.772, 2.421),
    -1.104,
    0.216,
)
guard(
    (-7.189, 8.448, -0.421),
    (-6.87, 9.42, -0.425),
    (-6.987, 9.736, 0.909),
    (-7.222, 8.906, 0.831),
    0.933,
    0.285,
)
use(13)
guard((1.326, 6.995, 1.456), (1.468, 7.759, 1.521), (3.155, 7.369, 2.461), (3.096, 6.824, 2.388), -0.988)
guard((1.326, 6.995, 0.258), (1.468, 7.759, 0.399), (1.468, 7.759, 1.521), (1.326, 6.995, 1.456), 0.65)
use()
for a, b in [
    ((-7.163, 8.851, 0.746), (-5.491, 8.722, 2.443)),
    ((1.381, 6.986, 1.408), (3.091, 6.848, 2.407)),
]:
    beam(a, b, 0.138, 0.136, iron)
    box(*b, 0.377, 0.514, 0.149, plate, 0.021)
use(17)
for j in range(4):
    y = 8.615 + j * 0.21
    rod((-7.087, y, 0.823), (-5.578, y, 2.298), 0.064, iron)
use(10, -3)
# Forward crew quarters and aft drive pods are connected by their long upper rails.
for i in range(3):
    y = -0.421 - 1.58 * i
    beam((-9.212, y + 0.697, 1.531), (-8.544, y + 0.58, 1.801), 0.151, 0.171, plate)
    box(-8.998, y, 1.725, 0.516, 1.347, 0.138, iron, 0.014)
    for m in [-1, 1]:
        box(-8.899, y + m * 0.539, 1.814, 0.394, 0.171, 0.062, plate, 0.008)
        bolt(-8.989, y + m * 0.539, 1.856, 0.036)
    for s in [0, 1, 2]:
        cyl(-9.756 + 0.076 * s, y, 0.902, 0.566, 0.023, iron if s != 1 else brass, X, 28)
use()
# Cover where the two deck levels meet.
for a, b, h in [
    ((-7.606, -5.097), (-6.76, -5.097), 0.567),
    ((-1.531, -4.622), (0.219, -4.622), 0.756),
    ((4.592, -4.65), (5.421, -4.65), 0.62),
]:
    for i in range(2):
        x = a[0] + (i + 0.5) * (b[0] - a[0]) * 0.5
        box(x, a[1], h + 0.049, (b[0] - a[0]) * 0.5 - 0.02, 0.487, 0.183, plate, 0.016)
        for yy in [-0.149, 0.143]:
            bolt(x - 0.106, a[1] + yy, h + 0.151)
use(10)
# Velour cushions and stitched canvas on all four bunks.
part = "Interior"
for x in [-6.713, -4.346]:
    for base in [0.402, 1.286]:
        use(10, -12 if base > 1 else 0)
        for off in range(5):
            box(
                x - 0.601 + off * 0.17,
                -0.997,
                base + 0.219,
                0.019,
                0.034,
                0.124,
                leather if off == 0 else timber,
            )

        for ss in [-1, 1]:
            box(x + 0.724 + ss * 0.206, -0.521, base + 0.27, 0.039, 0.702, 0.021, blanket, 0.004)
use()
# Structural braces spanning the cutaway. Low lights run under the lockers.
part = "North"
for x, y, z in [(-5.106, 0.076, 2.375), (3.739, -0.077, 2.365), (-3.504, 9.428, 2.364)]:
    beam((x - 1.231, y - 0.17, z - 0.13), (x + 1.054, y - 0.146, z + 0.097), 0.062, 0.071, heavy)
    box(x, y - 0.183, z - 0.055, 0.256, 0.174, 0.318, iron, 0.012)
use(10)
part = "Interior"
for x in [-6.462, -5.973, -4.677, -3.934]:
    box(x, -1.004, 0.222, 0.151, 0.033, 0.109, leather, 0.006)
    box(x, -1.026, 0.222, 0.087, 0.023, 0.051, brass)
use(SPINE)
for y in [2.961, 1.24]:
    box(0.97, y, 1.331, 0.106, 0.21, 0.457, coal, 0.017)
    for k in [0, 1, 2]:
        box(0.906, y, 1.207 + 0.124 * k, 0.037, 0.094, 0.052, amber if k == 0 else brass)
area(-0.134, 2.873, 2.409, 1.244, 29, "ffb564", (-0.149, 2.618, 0.02), 1.986)
lamp(-1.335, -1.225, 1.424, "ff923e", 12, 0.154)
area(7.837, -2.152, 2.881, 1.148, 6, "b0dbff", (8.052, -2.243, 1.663), 0.50, deck_only=True)


use(17)
# Bevelled returns back the raked faces, so the cut line has no exposed void.
part = "Frame"
inset(
    (-7.14, 8.887, 0.417), (-5.36, 8.802, 0.507), (-5.388, 8.802, 2.445), (-7.151, 8.887, 0.796), 0.142, heavy
)
use(13)
inset(
    (1.229, 7.094, 0.168), (3.149, 7.062, 0.168), (3.163, 7.065, 2.431), (1.293, 7.073, 1.364), 0.243, heavy
)
use(13, 17)
inset((1.141, 6.959, 0.156), (1.158, 4.941, 0.157), (1.158, 4.944, 2.246), (1.141, 6.958, 1.491), 0.211, coal)
use(17)
inset((-0.531, 6.988, 0.104), (1.23, 6.988, 0.104), (1.23, 6.988, 2.013), (-0.531, 6.988, 2.217), 0.191, iron)
use(17)
box(-0.566, 6.152, 2.272, 0.386, 1.768, 0.364, heavy, 0.034)
box(-0.566, 6.152, 2.469, 0.481, 1.768, 0.106, plate, 0.017)
for sign in [-1, 1]:
    box(-0.55, 6.086 + 0.687 * sign, 1.096, 0.323, 0.219, 2.123, iron, 0.023)
    box(-0.75, 6.086 + 0.687 * sign, 1.516, 0.136, 0.114, 0.241, plate, 0.006)
worklight(0.131, 6.317, 2.042, 0.653, power=8)
# A dogleg links the garden to engineering. The header forms the inside corner.
box(0.291, 5.328, 2.178, 1.827, 0.619, 0.276, heavy, 0.032)
for j in range(5):
    box(-0.389 + j * 0.319, 5.146, 2.34, 0.294, 0.701, 0.117, plate, 0.015)
    for d in [-1, 1]:
        bolt(-0.415 + j * 0.319, 5.146 + d * 0.26, 2.408)
use(13)
beam((1.183, 5.238, 2.249), (2.706, 5.228, 2.374), 0.422, 0.178, iron)
for yy in [5.072, 5.384]:
    beam((1.14, yy, 2.339), (2.645, yy, 2.427), 0.057, 0.062, plate)
use(1, -2)
# Details on the docking ring, floor jamb and equipment lockers.
with recessed_collar():
    for i in range(16):
        theta = i * tau / 16
        x = 2.627 + 0.704 * cos(theta)
        h = 0.31 + 0.704 * sin(theta)
        cyl(x, -5.777, h, 0.034, 0.047, brass, Y, 7)
use()
for x, y, z in [
    (-2.441, -5.178, 0.69),
    (-0.864, -4.578, 0.779),
    (0.719, -4.661, 0.628),
    (4.563, -4.651, 0.639),
    (7.22, -4.68, 0.74),
]:
    box(x, y, z, 0.523, 0.537, 0.21, iron, 0.023)
    box(x, y - 0.284, z, 0.231, 0.031, 0.074, coal)
    for i in [-1, 1]:
        for j in [-1, 1]:
            bolt(x + 0.196 * i, y + 0.172 * j, z + 0.12, 0.024)
area(0.343, 3.35, 2.016, 1.284, 26, "ffbc7a", (0.51, 4.097, 0.0), 1.911)
area(0.183, -0.897, 1.749, 0.987, 19, "ffa452", (0.572, -1.677, 0.131), 0.471)
area(-4.352, -1.9, 3.632, 4.352, 21, "fbe1ba", (-4.439, -2.907, 0.618), 2.34)
area(-7.79, 10.47, 5.18, 5.079, 96, "f7d8bc", (-6.717, 8.967, 1.17), 2.973)
area(1.231, 8.16, 4.226, 3.677, 65, "ffe4c1", (2.202, 7.063, 1.63), 1.66)


use(1, -2)
# Continuous cap and ribs on the split gangway. Raked housings around the
# docking ring carry the load to the underbody rather than a flat panel.
part = "Frame"
with recessed_collar():
    for sx in [-1, 1]:
        xx = 2.627 + sx * 1.175
        box(xx, -5.053, -0.029, 0.246, 0.672, 0.834, coal, 0.025)
        box(xx, -5.382, -0.256, 0.229, 0.164, 0.267, plate, 0.017)
        for z in [0.447, -0.561]:
            box(xx, -5.303, z, 0.375, 0.51, 0.156, heavy, 0.016)
            for sy in [-1, 1]:
                bolt(xx + sy * 0.107, -5.361, z + 0.085, 0.029)
        beam((xx, -4.789, 0.58), (xx, -5.326, 0.322), 0.173, 0.237, iron)
    for i in range(12):
        a = i * tau / 12
        x = 2.627 + 0.567 * cos(a)
        z = 0.31 + 0.567 * sin(a)
        cyl(x, -5.616, z, 0.042, 0.097, plate, Y, 8)
use(10, -3)
# The living module's stern truss is continuous over all three engine bells.
for q in [-0.197, 0.144]:
    beam((-9.005 + q, 0.216, 1.608), (-9.005 + q, -4.142, 1.581), 0.087, 0.119, iron)
for n in range(3):
    y = -0.395 - n * 1.619
    box(-9.004, y, 1.778, 0.549, 0.478, 0.117, plate, 0.018)
    for side in [-1, 1]:
        for j in [-1, 1]:
            bolt(-9.002 + 0.191 * side, y + 0.161 * j, 1.841, 0.022)
    for j in range(9):
        a = j * tau / 9
        cyl(-10.116 - 0.061 * n, y + 0.551 * cos(a), 0.902 + 0.551 * sin(a), 0.019, 0.092, iron, X, 6)
    box(-9.112, y + 0.633, 1.527, 0.361, 0.121, 0.39, coal, 0.014)
beam((-9.023, -4.121, 1.553), (-8.407, -4.819, 0.569), 0.168, 0.184, plate)
beam((-8.567, -4.106, 1.541), (-7.988, -4.983, 0.581), 0.158, 0.173, iron)
use(17)
for j in range(6):
    y = 7.111 + j * 0.21
    box(-1.183, y, 1.071, 0.25, 0.037, 0.024, iron, 0, (rand() - 0.5) * 0.4)
for i in range(7):
    x = -5.066 + i * 0.219
    box(x, 8.989, 1.956, 0.137, 0.123, 0.229, heavy, 0.008)
    box(x, 8.911, 1.871, 0.076, 0.023, 0.037, brass)
for i in range(8):
    angle = i * tau / 8
    rod(
        (-5.654, 7.118 + 0.75 * cos(angle), 1.038 + 0.75 * sin(angle)),
        (-5.792, 7.118 + 0.688 * cos(angle), 1.038 + 0.688 * sin(angle)),
        0.02,
        plate,
    )
for j in range(4):
    y = 7.592 + j * 0.213
    box(-4.989, y, 0.176, 0.946, 0.166, 0.25, coal, 0.01)
    box(-5.117, y, 0.31, 0.342, 0.092, 0.04, brass)
use()
# Add life to the industrial surface. All run lights have grounded fittings.
for x, y, h in [
    (-5.797, -0.273, 1.64),
    (-6.405, 7.041, 0.861),
    (-0.619, 2.453, 0.73),
    (-0.35, 3.624, 0.604),
    (1.376, 0.682, 1.451),
    (5.784, -0.692, 1.353),
]:
    lamp(x, y, h, "ffb164", 6.1, 0.313)
for x, y in [(6.62, 4.25), (4.32, 5.026), (6.695, 5.379)]:
    lamp(x, y, 1.273, "ffedaa", 11, 0.292)
area(5.99, 4.868, 2.123, 2.589, 46, "ffee99", (5.932, 3.412, 0.603), 0.51)
area(5.981, 6.981, 2.467, 3.899, 18, "d8d694", (4.673, 5.712, 1.017), 1.381)
area(-7.061, -2.537, 2.627, 1.669, 11, "ffc07e", (-6.327, -2.187, 0.137), 0.923)
area(-4.572, 5.82, 2.612, 2.158, 21, "ffb261", (-4.33, 6.489, 0.861), 1.343)
lamp(4.727, -0.961, 1.574, "ffc270", 4.38, 0.172)
lamp(-5.114, -1.321, 1.603, "ffb56b", 4.76, 0.252)
