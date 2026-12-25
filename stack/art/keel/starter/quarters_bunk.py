"""Fold-up rack. Both bearing centres and the stowed pose use the same axle."""

from math import cos, exp, pi, sin

from cabin_parts import BOTH, Part, Y, band, buckle, cushion, oval, pull, surface

AXLE = (-1.735, -4.22, .438)
PAN_OFFSET = .188


def _pan(f):
    # The underside faces the room by day. Leave the two end landings bare
    # where the pan bears on the rubber stops in the deployed position.
    f.box((0, 0, -.014), (.864, 2.096, .07), 'gunmetal', .009, .041)
    f.box((0, 0, .021), (.827, 2.057, .018), 'basalt', .005, .033)
    underside = f.at((0, 0, -.049), pitch=pi)
    for s in BOTH:
        f.box((s * .423, 0, .006), (.033, 2.046, .082), 'anodised', .006)
        f.box((0, s * 1.032, .01), (.799, .031, .077), 'anodised', .007)
        f.cyl((-PAN_OFFSET, s * 1.026, 0), .034, .074, 'steel', Y, n=16)
        f.cyl((-PAN_OFFSET, s * 1.041, 0), .059, .016, 'brass', Y, n=12)
        p = underside.at((0, s * .488, 0))
        p.box((0, 0, .005), (.784, .935, .016), 'basalt', .004, .045)
        p.box((0, 0, .014), (.739, .892, .013), 'enamel', .004, .035)
        for i in BOTH:
            for j in BOTH:
                p.screw(.33 * i, .4 * j, .022, .012)
        p.box((.169, 0, .022), (.283, .224, .01), 'basalt', .004, .017)
        for j in range(4):
            v = .047 * (j - 1.5)
            p.box((.169, v, .028), (.233, .028, .009), 'black', .003)
            p.at((.169, v + .012, .035), pitch=-.41).box(
                (0, 0, 0), (.239, .022, .007), 'anodised', .002)
        p.box((-.193, 0, .027), (.048, .663, .015), 'gunmetal', .004, .01)
        for v in BOTH:
            p.screw(-.193, .298 * v, .035, .013)
    underside.box((0, 0, .013), (.782, .042, .039), 'anodised', .006)
    edge = f.at((.435, 0, .007), pitch=pi / 2, yaw=pi / 2)
    edge.box((0, 0, 0), (.372, .079, .022), 'basalt', .004, .013)
    pull(edge.at((0, 0, .009)), .211, depth=.033)
    for y in (-.945, -.534, .534, .945):
        edge.screw(y, 0, .007, .012)


def _pillow(f):
    # Pinched flange, full shoulders and a shallow depression in the filling.
    rows = []
    for z, w, h, crease in (
        (.126, .224, .121, 0), (.157, .275, .151, .003),
        (.189, .306, .166, .005), (.199, .312, .17, .004),
        (.205, .301, .166, .007), (.237, .274, .143, .009),
        (.259, .216, .11, .005), (.265, .138, .065, .002),
        (.254, .076, .035, 0), (.249, .023, .01, 0),
    ):
        points = oval(0, 0, z, w, h, power=.52, n=32)
        rows.append([(x, y, v + crease * (sin(44 * x + 12 * y) + .63 * cos(64 * y - 18 * x)))
                     for x, y, v in points])
    surface(f, rows, 'linen')
    f.pipe(rows[3] + [rows[3][0]], .0042, 'welt', n=5)
    for s in BOTH:
        f.box((s * .24, .156, .152), (.059, .059, .045), 'webbing', .007)


def _loft(x, y):
    # A pair of diagonally bunched folds sits across the stitched channels.
    # Tension flattens the filling immediately beneath each retaining strap.
    u = x / .39
    seam = cos(2 * pi * u) ** 16
    checks = cos(12.5 * y + .22 * sin(7 * u)) ** 12
    pull_down = sum(exp(-((y - centre) / .045) ** 2) for centre in (-.764, .319))
    diagonal = .023 * exp(-((y + .35 - .52 * x) / .058) ** 2)
    diagonal -= .013 * exp(-((y + .413 - .52 * x) / .047) ** 2)
    diagonal += .014 * exp(-((y - .138 + .41 * x) / .058) ** 2)
    ripple = .009 * sin(32 * x + 7 * y + sin(15 * y)) + .007 * sin(13 * x - 14 * y)
    turn = .034 * exp(-((y - .53 - .021 * u) / .046) ** 2)
    return .208 + turn - .022 * u**6 - .027 * pull_down + (1 - pull_down) * (
        diagonal + ripple - .021 * seam - .013 * checks)


def _fold(y):
    # The lower contour tucks the blanket in over the sides of the ticking.
    edge = [(.425, .086), (.43, .121), (.421, .155), (.408, .169)]
    pts = []
    for x, z in [(-x, z) for x, z in edge]:
        pts.append((x, z + .011 * sin(17 * y) + .006 * sin(32 * y)))
    for i in range(-16, 17):
        x = .39 * i / 16
        pts.append((x, _loft(x, y)))
    for x, z in reversed(edge):
        pts.append((x, z + .013 * sin(14 * y) + .004 * cos(40 * y)))
    pts += [(.412, .087), (.402, .126), (.366, .129),
            (-.366, .129), (-.402, .126), (-.412, .087)]
    row = []
    for x, z in pts:
        # Cloth pulled towards the head is less tightly tucked than at the foot.
        end = max(0, (y - .32) / .29) ** 2
        dy = end * (.026 * sin(10 * x - 1) - .041 * x)
        dx = .006 * sin(21 * y + 2 * x) + .004 * sin(9 * y + 5 * x)
        row.append((x + dx, y + dy, z))
    return row


def _restraint(f, row):
    path = [(-.428, .038)] + [(x, z + .003) for x, _, z in row[:-6]] + [(.428, .038)]
    strap = f.at((0, row[20][1], 0), yaw=-pi / 2)
    band(strap, [(0, x, z) for x, z in path], .045, .008, 'tie')
    clasp = strap.at((0, .236, .183))
    clasp.box((0, 0, -.001), (.062, .074, .012), 'webbing', .003)
    buckle(clasp.at((0, 0, .005)), .061, .071, 'brass')
    for s in BOTH:
        f.box((s * .428, row[20][1], .049), (.025, .062, .032), 'brass', .004)


def _quilt(f):
    ys = [-1.004 + j * 1.598 / 56 for j in range(57)]
    for centre in (-.764, .319):
        ys[min(range(len(ys)), key=lambda i: abs(ys[i] - centre))] = centre
    rows = [_fold(y) for y in ys]
    surface(f, rows, 'quilt')
    for i in (1, 39):
        f.pipe([row[i] for row in rows], .0035, 'welt', n=5)
    for i in (12, 20, 28):
        f.pipe([row[i] for row in rows[:-5]], .0024, 'seam', n=4)
    f.pipe(rows[-1][:-6], .005, 'woolTrim', n=6)
    f.pipe(rows[-6][2:39], .0035, 'woolTrim', n=5)
    for centre in (-.764, .319):
        _restraint(f, rows[ys.index(centre)])


def build(k):
    k.group('Bunk')
    f = Part(k, AXLE).at((PAN_OFFSET, 0, 0))
    _pan(f)
    cushion(f, [(0, 0, .025, .381, .995), (0, 0, .044, .41, 1.025),
                (0, 0, .104, .41, 1.025), (0, 0, .126, .399, 1.012),
                (0, 0, .135, .378, .993)], 'linen', power=.151, n=40)
    _pillow(f.at((.024, .803, 0), yaw=-.047))
    _quilt(f)
