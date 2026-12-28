"""Functional furniture kits, attached only while the relevant room is online."""


def single_berth(x, y, facing):
    box(x, y, 0.235, 2.05, 0.919, 0.369, heavy, 0.038, cut=0.071)
    for i in [-1, 0, 1]:
        xx = x + 0.659 * i
        box(xx, y + 0.458 * facing, 0.244, 0.616, 0.045, 0.266, timber, 0.01)
        box(xx, y + 0.488 * facing, 0.293, 0.169, 0.028, 0.041, brass, 0.005)
    box(x, y, 0.402, 2.042, 0.936, 0.14, coal, 0.021)
    box(x, y, 0.547, 1.971, 0.887, 0.169, blanket, 0.056)
    cushion(x + 0.724, y, 0.668, 0.458, 0.784, 0.248, pillow)
    duvet(x, y, 0.402)
    for sign in [-1, 1]:
        box(x + sign * 1.04, y, 0.527, 0.093, 0.944, 0.939, timber, 0.025)
    box(x + 0.63, y - 0.45 * facing, 1.167, 0.434, 0.119, 0.14, plate, 0.019)
    box(x + 0.63, y - 0.367 * facing, 1.127, 0.329, 0.031, 0.051, amber)
    # Brackets reach the actual recessed bulkhead on either bed layout.
    for sign in (-1, 1):
        post = x + 0.63 + 0.144 * sign
        box(post, y - 0.563 * facing, 1.176, 0.038, 0.221, 0.058, heavy, 0.007)
        cyl(post, y - 0.388 * facing, 1.191, 0.014, 0.01, brass, Y, 6)
    box(x + 0.63, y - 0.411 * facing, 1.255, 0.434, 0.138, 0.036, iron, 0.006)
    for sign in (-1, 1):
        for k in range(3):
            xx = x + 0.659 * (k - 1)
            cyl(xx + 0.222 * sign, y + 0.484 * facing, 0.244, 0.013, 0.011, plate, Y, 6)


def cabins(x, y):
    # Short L-shaped returns give privacy and preserve the south/east aisle.
    for sign in [-1, 1]:
        xx = x + sign * 1.54
        single_berth(xx, y + 1.72, -1)
        for h in [0.177, 2.208]:
            box(xx, y + 1.033, h, 2.723, 0.093, 0.097, iron, 0.009)
        box(xx + sign * 1.18, y + 1.583, 1.207, 0.111, 1.111, 2.295, plate, 0.016)
        box(xx + sign * 0.984, y + 1.051, 1.126, 0.419, 0.116, 2.121, wood, 0.018)
        drawer(xx, y - 1.771, 0.044, 1.317, 0.739, 0.831, pi, heavy)
        box(xx, y - 1.771, 0.906, 1.368, 0.8, 0.087, timber, 0.016)
        box(xx, y - 1.968, 1.239, 0.922, 0.132, 0.568, coal, 0.023)
        box(xx, y - 1.891, 1.241, 0.822, 0.026, 0.463, port)
        for j in range(3):
            box(
                xx - 0.12, y - 1.874, 1.339 - j * 0.066, 0.337 - 0.051 * j, 0.018, 0.012, sea if j else teal
            )
        box(xx, y - 1.598, 0.964, 0.491, 0.164, 0.026, black, cut=0.023)
        for i in range(8):
            for j in range(2):
                box(
                    xx + 0.052 * (i - 3.5),
                    y - 1.632 + 0.068 * j,
                    0.986,
                    0.046,
                    0.054,
                    0.018,
                    iron if j else rib,
                )
        mug(xx + 0.467, y - 1.656, 0.948)
        lamp(xx, y + 1.297, 1.454, "ffd292", 6.1, 0.44)
    box(x, y + 1.324, 1.231, 0.113, 2.056, 2.352, heavy, 0.011)
    box(x, y + 1.323, 2.422, 0.211, 2.152, 0.082, plate)
    box(x, y + 0.319, 1.245, 0.214, 0.154, 2.362, iron, 0.018)
    for dx in [-0.063, 0.063]:
        box(x + dx, y + 1.366, 1.241, 0.034, 1.782, 1.671, timber)


def records_desk():
    # Fixed wall locker and workbench in the sleeping module. There is no
    # second galley. A seated crew member approaches from the open aisle.
    for i in range(3):
        y = -1.626 - i * 1.157
        drawer(-2.198, y, 0.058, 0.847, 0.613, 1.953 if i == 2 else 0.769, -pi / 2, heavy)
    box(-2.337, -2.25, 0.866, 0.864, 2.27, 0.083, timber, 0.015)
    box(-2.185, -2.164, 1.235, 0.083, 1.376, 0.733, coal, 0.019)
    box(-2.24, -2.164, 1.252, 0.036, 1.274, 0.562, glass)
    for i in range(5):
        box(
            -2.267,
            -1.836 - 0.04 * i,
            1.407 - 0.073 * i,
            0.023,
            0.45 + i * 0.08,
            0.019,
            amber if i == 0 else plate,
        )
    box(-2.535, -2.192, 0.936, 0.261, 0.716, 0.048, iron, 0.015)
    for j in range(3):
        box(-2.438 - j * 0.07, -2.192, 0.967, 0.04, 0.663, 0.022, plate)
    for i in range(4):
        box(
            -2.238,
            -2.932,
            0.92 + i * 0.056,
            0.45,
            0.402,
            0.05,
            leather if i % 2 else linen,
            0.008,
            0.043 * i,
        )
    box(-2.122, -2.242, 1.886, 0.424, 2.206, 0.078, timber, 0.016)
    for i in range(12):
        box(
            -2.128,
            -1.443 - 0.137 * i,
            2.088,
            0.301,
            0.113,
            0.337 - 0.026 * (i % 3),
            [clay, iron, leather, blanket][i % 4],
            0.008,
        )
    worklight(-2.235, -2.21, 1.807, 1.286, power=7, a=-pi * 0.5)


def navigation_desk():
    for i in range(5):
        drawer(3.34 + 0.481 * i, -0.614, 0.047, 0.469, 0.697, 0.839, 0, heavy)
    box(4.3, -0.666, 0.92, 2.514, 0.838, 0.093, timber, 0.023)
    for i in [-1, 1]:
        x = 4.285 + 0.61 * i
        box(x, -0.458, 1.441, 1.152, 0.199, 0.83, iron, 0.019)
        box(x, -0.569, 1.441, 1.057, 0.036, 0.736, coal, 0.013)
        box(x, -0.599, 1.441, 1.014, 0.029, 0.69, port)
        for radius in [0.109, 0.213, 0.299]:
            lathe((x, -0.62, 1.436), Y, [(-0.013, radius - 0.007), (0, radius)], brass, 32, False)
        for a in [0.17 + i, 0.91 - i, 1.296 * i]:
            cyl(x + 0.213 * cos(a), -0.641, 1.436 + 0.213 * sin(a), 0.023, 0.028, teal, Y, 8)
        box(x, -0.861, 0.988, 0.921, 0.28, 0.056, iron, 0.007)
        for j in range(11):
            for k in range(3):
                box(
                    x + 0.073 * (j - 5),
                    -0.772 - 0.077 * k,
                    1.027,
                    0.065,
                    0.054,
                    0.034,
                    amber if j == 8 and k == 1 else plate,
                )
    box(4.188, -0.467, 2.071, 2.564, 0.34, 0.091, plate, 0.009)
    box(4.189, -0.576, 2.014, 1.443, 0.046, 0.016, warm)
    for k in range(2):
        x = 2.377 + 0.469 * k
        drawer(x, -0.5, 0.073, 0.457, 0.567, 2.044, 0, plate)


def waypoint_table():
    x, y = 4.747, -2.505
    cyl(x, y, 0.142, 0.465, 0.172, heavy, Z, 10)
    cyl(x, y, 0.483, 0.238, 0.661, iron, Z, 12)
    cyl(x, y, 0.822, 0.548, 0.141, plate, Z, 12)
    cyl(x, y, 0.916, 0.518, 0.062, brass, Z, 12)
    cyl(x, y, 0.961, 0.472, 0.04, port, Z, 12)
    for r in [0.219, 0.357]:
        lathe((x, y, 0.981), Z, [(0, r - 0.009), (0.011, r)], rib, 24, False)
    for i in range(6):
        a = i * 1.67
        cyl(x + 0.359 * cos(a), y + 0.359 * sin(a), 0.998, 0.024, 0.019, teal if i % 2 else amber, Z, 8)
    cyl(x, y, 1.109, 0.047, 0.224, glass)
    bulb(x, y, 1.229, 0.179, 0.179, 0.179, sea, 14)
