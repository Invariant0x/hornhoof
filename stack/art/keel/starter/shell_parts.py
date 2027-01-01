"""Hull profiles, impact plates and bow components. X starboard, Y ahead, metres."""

from math import atan2, cos, hypot, pi, sin

# Walk the outside counterclockwise, so a positive depth is always inboard.
OUTLINE = (
    (-1.92, -6.00), (1.92, -6.00), (2.40, -5.50), (2.40, 3.80),
    (1.98, 5.12), (1.14, 6.00), (-1.14, 6.00), (-1.98, 5.12),
    (-2.40, 3.80), (-2.40, -5.50),
)
SIDES = (-1, 1)
UP = (0, 0, 1)
DOWN = (0, 0, -1)
JOINT = 1.13
TOP = 2.55


def direction(a, b):
    x, y = b[0] - a[0], b[1] - a[1]
    length = hypot(x, y)
    return x / length, y / length


def rim(depth, outline=OUTLINE):
    """Parallel contour with mitred corners. The stern plate is 20 cm thick."""
    result = []
    for i, b in enumerate(outline):
        u, v = direction(outline[i - 1], b)
        x, y = direction(b, outline[(i + 1) % len(outline)])
        previous = depth * (5 / 6 if i == 1 else 1)
        following = depth * (5 / 6 if i == 0 else 1)
        det = u * y - v * x
        result.append((b[0] + (x * previous - u * following) / det,
                       b[1] + (y * previous - v * following) / det))
    return result


def rectangle(x0, y0, x1, y1, cut):
    if not cut:
        return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    return [(x0 + cut, y0), (x1 - cut, y0), (x1, y0 + cut), (x1, y1 - cut),
            (x1 - cut, y1), (x0 + cut, y1), (x0, y1 - cut), (x0, y0 + cut)]


def halfplane(polygon, a, b, c):
    """Clip a convex armour plate or a paint stripe to ax + by >= c."""
    out = []
    for p, q in zip(polygon[-1:] + polygon[:-1], polygon):
        d, e = (a * x + b * y - c for x, y in (p, q))
        if d * e < -1e-12:
            out.append(tuple(x + (y - x) * d / (d - e) for x, y in zip(p, q)))
        if e >= -1e-9:
            out.append(q)
    return out


def stripe(polygon, x, width, slope=0.58):
    left = halfplane(polygon, 1, -slope, x)
    return halfplane(left, -1, slope, -x - width)


def loft(k, loops, mat, bevel=0, closed=False):
    """CCW station loops along the extrusion. Closed loops form hollow trim."""
    n, count = len(loops[0]), len(loops)
    faces = []
    for j in range(count if closed else count - 1):
        a, b = j * n, ((j + 1) % count) * n
        for i in range(n):
            end = (i + 1) % n
            faces.append((a + i, a + end, b + end, b + i))
    if not closed:
        faces.extend((tuple(reversed(range(n))), tuple(range(n * (count - 1), n * count))))
    k.mesh([v for row in loops for v in row], faces, mat, bevel=bevel,
           segments=1 if bevel <= .009 else 2)


def band(k, front, back, z0, z1, mat, bevel=0, outline=OUTLINE):
    """Continuous closed perimeter, with no internal faces at the miters."""
    section = ((front, z0), (front, z1), (back, z1), (back, z0))
    loft(k, [[(x, y, z) for x, y in rim(d, outline)] for d, z in section], mat, bevel, closed=True)


def offset(p, axis, distance):
    return tuple(c + t * distance for c, t in zip(p, axis))


def bolt(k, point, axis=UP, r=.018, mat="steel", seat=True):
    if seat:
        k.cyl(offset(point, axis, .001), r * 1.29, .004, "rubber", axis=axis, n=8)
    k.cyl(offset(point, axis, .0025), r, .012, mat, axis=axis, n=6, r2=r * .87)


def elbows(points, radius, steps=4):
    """Keep the specified end couplings and soften intermediate pipe turns."""
    result = [points[0]]
    for a, b, c in zip(points, points[1:], points[2:]):
        def shoulder(dest):
            delta = tuple(y - x for x, y in zip(b, dest))
            scale = min(.45, radius / hypot(*delta))
            return offset(b, delta, scale)
        p, q = shoulder(a), shoulder(c)
        for step in range(steps + 1):
            t = step / steps
            result.append(tuple((1-t)**2 * x + 2*t*(1-t) * y + t*t * z
                                for x, y, z in zip(p, b, q)))
    result.append(points[-1])
    return result


class Edge:
    """Local wall coordinate system. u follows the outline, d points inboard."""

    def __init__(self, k, index):
        self.k = k
        self.index = index
        self.a = OUTLINE[index]
        self.b = OUTLINE[(index + 1) % len(OUTLINE)]
        self.length = hypot(self.b[0] - self.a[0], self.b[1] - self.a[1])
        self.x, self.y = direction(self.a, self.b)
        self.normal = (self.y, -self.x, 0)
        self.inboard = (-self.y, self.x, 0)
        self.tangent = (self.x, self.y, 0)
        self.yaw = atan2(self.y, self.x)

    def point(self, u, d, z):
        return (self.a[0] + self.x * u - self.y * d,
                self.a[1] + self.y * u + self.x * d, z)

    def span(self, depth):
        stations = rim(depth)
        return stations[self.index], stations[(self.index + 1) % len(stations)]

    def footprint(self, outer, inner):
        a, b = self.span(outer)
        c, d = self.span(inner)
        return [a, b, d, c]

    def beam(self, u, d, z, width, depth, height, mat, bevel=0, pitch=0):
        self.k.box(self.point(u, d, z), (width, depth, height), mat, bevel=bevel,
                   rot=(0, pitch, self.yaw), segments=1)

    def plate(self, points, outer, inner, mat, bevel=0):
        rings = [[self.point(u, d, z) for u, z in points] for d in (inner, outer)]
        loft(self.k, rings, mat, bevel)

    def inset(self, u, d, z, width, height, depth, mat, cut, bevel=0):
        profile = rectangle(u - width / 2, z - height / 2, u + width / 2, z + height / 2, cut)
        self.plate(profile, d - depth / 2, d + depth / 2, mat, bevel)

    def stencil(self, label, u, d, z, size, mat):
        self.k.text(label, self.point(u, d, z), size, mat, rot=(pi / 2, 0, self.yaw))


def scuff_paint(e, skin, bounds, cut, continuous):
    """Cut paired safety bands through both folds, including worn edges."""
    a, z0, b, z1 = bounds
    safe = rectangle(a+.014, z0+.014, b-.014, z1-.014, cut)
    base, height = (.082, 2.383) if continuous else (z0, z1-z0)
    slope = .88 * (b-a) / height
    for dx, w in ((-.298, .393), (.253, .144)):
        start = a + dx * (b-a) - slope*base
        band = stripe(safe, start, w * (b-a), slope)
        if len(band) < 3:
            continue
        loft(e.k, [[skin(x, y, r) for x, y in band] for r in (-.001, .0018)], "hull_enamel")
        # Small impacts cross the paint boundary and reveal bare plate.
        for i, t in enumerate((.102, .299, .331, .719, .86)):
            y = z0 + (z1-z0) * t
            x = start + slope*y + (w*(b-a) if i % 2 else 0)
            if not a + cut < x < b - cut:
                continue
            marks = [(-.026, -.009), (.003, -.005), (.017, -.012), (.032, .011), (.005, .008)]
            loft(e.k, [[skin(x+u, y+v, d) for u, v in marks] for d in (.001, .0023)], "hull_land")


def scuff_plate(e, a, b, z0, z1, outward, pitch, paint=False):
    """A raked impact cheek. Safety paint and studs follow the folded skin."""
    cut = min(.11, (b - a) * .15, (z1 - z0) * .16)
    panel = rectangle(a, z0, b, z1, cut)

    def skin(x, y, rise=0):
        return e.point(x, -outward + pitch * (y - z0) - rise, y)

    loft(e.k, [[e.point(x, .005, y) for x, y in panel], [skin(*p) for p in panel]],
         "panel", .011)
    if paint:
        scuff_paint(e, skin, (a, z0, b, z1), cut, e.index in (2, 8))
    for x in (a + .054, b - .054):
        for y in (z0 + cut + .025, z1 - cut - .025):
            bolt(e.k, skin(x, y, .001), e.normal, .02)


def rangefinder(e):
    """A recessed optical barrel, protected by the two forward rubbing shoes."""
    k, m, z = e.k, e.length/2, .422
    point = e.point(m, -.502, z)
    # Distances along the optical axis, radii in the plane of the instrument.
    for profile, mat in (
        ([(0, .198), (.037, .214), (.079, .207), (.084, .151), (0, .151)], "hull_land"),
        ([(.017, .15), (.091, .15), (.097, .136), (.097, .112), (.017, .112)], "brass"),
        ([(.031, .113), (.103, .105), (.112, .096), (.112, .083), (.03, .079)], "rubber"),
    ):
        k.lathe(point, e.normal, profile, mat, n=24, closed=True)
    k.cyl(e.point(m, -.554, z), .093, .032, "screen", axis=e.normal, n=24)
    k.ball(e.point(m, -.574, z), (.087, .036, .087), "tealglass", n=16, rings=8)
    for i in range(6):
        t = pi * (i + .5) / 3
        bolt(k, e.point(m+.179*cos(t), -.584, z+.179*sin(t)), e.normal, .016, seat=False)
    for side in SIDES:
        u = m + .372*side
        e.inset(u, -.508, z, .238, .377, .044, "black", .039, .005)
        for j in range(4):
            e.beam(u, -.543, z+(j-1.5)*.076, .194, .053, .027, "panel", .005)


def contact_shoe(e, side):
    """Tapered contact pads carry a push load clear of the optical aperture."""
    k, m = e.k, e.length/2
    loops = []
    for d, half, x, z0, z1 in ((-.074, .164, .891, -.147, .979),
                              (-.502, .139, .701, .035, .859),
                              (-.596, .122, .671, .082, .784)):
        u = m+x*side
        shape = rectangle(u-half, z0, u+half, z1, .057)
        loops.append([e.point(x, d, z) for x,z in shape])
    loft(k, loops, "panel", .012)
    u = m + .671*side
    e.inset(u, -.601, .433, .211, .659, .05, "rubber", .047, .009)
    for j in range(4):
        e.inset(u, -.626, .224+.139*j, .188, .104, .028, "basalt", .024)
    for z in (.121, .72):
        bolt(k, e.point(u, -.596, z), e.normal, .022, "steel")
    # Upper cage doubles as a lifting point for the removable optics block.
    path = [(m+.931*side, -.086, .889), (m+.931*side, -.086, 1.021),
            (m+.707*side, -.456, .891), (m+.707*side, -.456, .791)]
    k.pipe(elbows([e.point(*p) for p in path], .062), .032, "hull_wear")


def prow(e):
    """Taper the lower bow under the windshield into a sacrificial push knee."""
    m = e.length / 2
    shell = []
    for d, x, z0, z1, cut in ((.021, 1.117, -.238, .963, .182),
                               (-.124, 1.059, -.179, .982, .186),
                               (-.491, .762, .096, .733, .105)):
        shape = rectangle(m-x, z0, m+x, z1, cut)
        shell.append([e.point(u, d, z) for u, z in shape])
    loft(e.k, shell, "hull_slate", .013)
    e.inset(m, -.485, .413, 1.198, .583, .052, "hull_iron", .073, .007)
    rangefinder(e)
    for side in SIDES:
        contact_shoe(e, side)
        # Inspection covers follow the sloped top skin.
        u = m + .327*side
        for j in range(3):
            d = .22 + j*.068
            z = .982 - (d-.124)*.679
            e.beam(u, -d, z, .348, .041, .038, "hull_iron", .005)
        e.beam(u, -.148, .985, .356, .057, .031, "hull_enamel", .006)


def cheek(e):
    """Recessed cooling bank and a protected vertical position light."""
    m = e.length/2
    e.inset(m, -.081, .59, .929, .541, .089, "hull_iron", .079, .007)
    e.inset(m, -.134, .59, .803, .421, .044, "black", .054)
    sign = 1 if e.index == 4 else -1
    for i in range(6):
        e.beam(m+sign*(i*.099-.221), -.169, .592, .059, .053, .326, "hull_land",
               .005, pitch=sign*.193)
    e.beam(m-.33*sign, -.16, .59, .041, .031, .256, "amber", .006)


def sill(e):
    k = e.k
    k.panel(e.footprint(0, .24), 0, 1.08, "armor")
    k.panel(e.footprint(-.02, .021), .094, .214, "hull_iron", bevel=.008)
    k.panel(e.footprint(-.038, .23), .986, 1.08, "panel", bevel=.009)
    k.panel(e.footprint(.164, .256), 1.046, 1.111, "rubber", bevel=.008)
    if e.index == 5:
        prow(e)
    else:
        scuff_plate(e, .017, e.length - .017, .253, .954, .118, .093, e.index in (3, 7))
        if e.index in (4, 6):
            cheek(e)


def demister(e):
    """The leaning window posts land on the front box girder and demister."""
    k, w, m = e.k, e.length, e.length / 2
    e.inset(m, .244, .553, w-.23, .824, .027, "basalt", .089, .004)
    e.inset(m, .251, .53, w-.464, .404, .029, "hull_slate", .061, .004)
    for side in SIDES:
        u = m + (w/2 - .152) * side
        e.beam(u, .234, .528, .154, .069, 1.056, "panel", .011)
        e.beam(u, .267, .482, .059, .014, .662, "hull_iron")
        for z in (.107, .864):
            e.beam(u, .237, z, .204, .059, .097, "hull_land", .006)
            bolt(k, e.point(u, .266, z), e.inboard, .023, "hull_wear")
    e.beam(m, .253, .922, w-.382, .042, .11, "armor", .008)
    n = round((w-.44) / .067)
    for j in range(n):
        e.beam(m + (j - (n-1)/2)*.067, .271, .922, .026, .008, .074,
               "black", pitch=-.28)
    for z, mat in ((.169, "copper"), (.22, "hull_wear")):
        k.rod(e.point(.161, .253, z), e.point(w-.161, .253, z), .021, mat)
    if e.index in (3, 7):
        e.beam(m, .254, .801, .464, .039, .043, "amber", .005)
        for i in range(5):
            e.beam(m, .267, .398+i*.063, .559, .014, .033, "hull_iron")
    else:
        e.beam(m, .264, .517, .296, .018, .061, "rubber", .004)
        e.beam(m, .271, .517, .129, .008, .023, "hull_wear")
