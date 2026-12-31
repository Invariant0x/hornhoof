"""Welded frame, service trunks and pilot glazing for the first Keel tug."""

from math import atan2, cos, hypot, pi, sin

from shell_bow import bow
from shell_deck import build_deck
from shell_parts import (
    JOINT, SIDES, TOP, Edge, bolt, elbows, loft, scuff_plate,
)
from shell_roof import build_roof


def finishes(k):
    # Heat-blued bodywork and the warmer alloy used for service fittings.
    for name, color, metal, rough in (
        ("hull_iron", "343A40", .76, .49), ("hull_cross", "50483F", .76, .45),
        ("hull_wear", "867262", .83, .45), ("hull_foil", "A39680", .62, .53),
        ("hull_oxide", "4B3C33", .66, .48), ("hull_land", "515253", .74, .51),
    ):
        k.finish(name, color, metal=metal, rough=rough)
    k.finish("hull_enamel", "A86821", metal=.34, rough=.51, kind="paint")
    k.finish("hull_slate", "414853", metal=.61, rough=.54, kind="paint")
    k.finish("hull_ochre", "E69528", metal=.26, rough=.47, kind="paint")


def strip(edge, a, b, d0, d1, z0, z1, mat, bevel=0):
    """Cut a wall course at a docking plane, or miter it at a hull corner."""
    def span(depth):
        p, q = edge.span(depth)
        wall = depth * (5 / 6 if edge.index == 0 else 1)
        if a > 0:
            p = edge.point(a, wall, 0)[:2]
        if b < edge.length:
            q = edge.point(b, wall, 0)[:2]
        return p, q

    p, q = span(d0)
    r, s = span(d1)
    edge.k.panel([p, q, s, r], z0, z1, mat, bevel=bevel)


def crown(e, a, b):
    """Twin roof lands, recessed gasket, transverse retaining dogs and pins."""
    depth = .1 if e.index == 0 else .12
    strip(e, a, b, 0, .24, 2.407, 2.486, "basalt")
    for d in (0, .198):
        strip(e, a, b, d, d + .042, 2.472, TOP, "hull_land", .006)
    strip(e, a, b, .087, .153, 2.482, 2.503, "rubber", .004)
    strip(e, a, b, .151, .172, 2.482, 2.516, "hull_wear", .003)
    # Leave the sill square at each of the three interfaces, including the
    # last millimetre beneath the gasket beside the rail end chamfer.
    for at, clipped in ((a+.033, a > 0), (b-.033, b < e.length)):
        if clipped:
            e.beam(at, depth, 2.505, .066, depth*1.61, .09, "hull_land")
            e.beam(at, depth, 2.456, .064, depth*2.12, .115, "hull_iron", .007)
    count = max(1, round((b - a) / .627))
    for j in range(count + 1):
        u = a + .164 + (b - a - .328) * j / count
        width = .174 if j in (0, count) else .103
        e.beam(u, depth, 2.503, width, 2 * depth + .023, .068, "hull_land", .006)
        e.beam(u, depth, 2.535, width - .012, depth*1.28, .012, "hull_iron", .003)
        for v in (depth * .553, depth * 1.447):
            bolt(e.k, e.point(u, v, TOP - .009), r=.022, mat="brass")
        if j % 2 == 0 and j < count and b - a > 1:
            v = u + (b - a - .328) / (count * 2)
            e.beam(v, depth, 2.514, .156, depth*.83, .04, "hull_iron", .005)
            e.beam(v, depth, 2.535, .091, depth*.36, .008, "black", .003)


def marker(e, u, z, width, height=.101):
    """Flush exterior repeater with an armoured eyebrow and end guards."""
    e.inset(u, -.047, z, width, height + .115, .1, "hull_iron", .05, .009)
    e.inset(u, -.101, z, width - .063, height + .056, .024, "black", .034)
    e.inset(u, -.114, z, width - .121, height, .023, "amber", .021, .004)
    e.beam(u, -.115, z + .042 + height / 2, width - .036, .088, .035, "panel", .006)


def afterbody(k):
    k.group("AftWall")
    e = Edge(k, 0)
    for a, b in ((0, 1.92 - JOINT), (1.92 + JOINT, e.length)):
        m = (a + b) / 2
        strip(e, a, b, 0, .24, 0, 2.454, "armor")
        crown(e, a, b)
        # Lower 1.41 m is the flat datum for the detachable thrust mounts.
        e.inset(m, -.017, 1.901, .706, .87, .048, "panel", .092, .009)
        e.inset(m, -.038, 1.79, .509, .385, .033, "black", .04)
        for j in range(5):
            e.beam(m, -.066, 1.641 + .072 * j, .469, .055, .03, "armor", .004)
        marker(e, m, 2.143, .557, .062)
        for u in (m - .313, m + .313):
            for z in (1.601, 2.235):
                bolt(k, e.point(u, -.042, z), e.normal)
            e.beam(u, .207, 1.213, .074, .04, 2.331, "hull_iron", .005)

    for index in (1, 9):
        corner = Edge(k, index)
        k.panel(corner.footprint(0, .24), 0, 2.451, "armor")
        crown(corner, 0, corner.length)
        scuff_plate(corner, .021, corner.length-.021, 1.446, 2.391, .117, .087, True)
        for z in (.173, 1.498, 2.328):
            corner.beam(corner.length / 2, .218, z, .443, .052, .113, "panel", .009)


def cargo_light(e, u):
    """A caged vertical work light set into the pressure liner."""
    k, z = e.k, 1.794
    e.inset(u, .204, z, .157, .406, .071, "hull_oxide", .038, .008)
    k.cyl(e.point(u, .234, z), .029, .218, "lamp", n=12)
    for sign in SIDES:
        k.cyl(e.point(u, .229, z + sign * .127), .044, .053, "brass", n=12, bevel=.004)
    for dz in (-.087, .005, .087):
        k.ring(e.point(u, .23, z + dz), .039, .005, "hull_oxide", n=12, m=5)
    for du in (-.023, .023):
        k.rod(e.point(u + du, .261, z - .107), e.point(u + du, .261, z + .107),
              .005, "hull_oxide", n=5)
    k.light(e.point(u, .403, z), "FFB566", 3.25, radius=.171)


def manifold(e, m, w):
    """Feed and return on a recessed service backboard, with two pipe saddles."""
    k = e.k
    e.inset(m, .191, 1.177, w-.142, 1.233, .057, "black", .079, .006)
    for i, mat in enumerate(("copper", "hull_wear")):
        x = m - w * .251 + .106 * i
        y = m + w * .272 - .112 * i
        z = 1.578 - .128 * i
        track = [(x, 2.044), (x, z+.177), (x+.177, z),
                 (y-.116, z), (y, z-.116), (y, .564)]
        k.pipe(elbows([e.point(u, .241, v) for u,v in track], .088), .029, mat, n=8)
        for u, v in ((x, 1.851), (y, .72)):
            k.cyl(e.point(u, .236, v), .038, .103, "panel", n=8)
    e.beam(m-w*.251+.053, .211, 2.061, .216, .105, .121, "hull_land", .006)
    e.beam(m+w*.272-.056, .224, .532, .257, .081, .118, "hull_land", .006)
    for u, z in ((m-w*.251+.054, 1.827), (m+w*.272-.056, .82)):
        e.beam(u, .244, z, .212, .059, .037, "hull_wear", .004)
    exchanger(e, m-.126, 1.093, w*.407, 6)


def exchanger(e, u, z, width, rows):
    e.inset(u, .221, z, width, .202 + rows*.061, .036, "hull_land", .056, .006)
    e.inset(u, .241, z, width-.09, .101 + rows*.061, .013, "basalt", .039)
    for i in range(rows):
        e.beam(u, .251, z + (i-(rows-1)/2)*.061, width-.146, .039, .024, "panel")
    for side in SIDES:
        e.beam(u+(width/2-.062)*side, .253, z, .033, .039, rows*.061+.036, "hull_wear")


def task_light(e, u):
    """An amber hood on the forward doorpost lights the edge of the worktop."""
    z = 1.768
    e.inset(u, .214, z, .149, .258, .058, "hull_oxide", .038, .005)
    e.beam(u, .247, z+.072, .155, .046, .049, "panel", .007)
    e.beam(u, .247, z, .057, .022, .104, "lamp", .005)
    e.beam(u, .261, z-.016, .089, .023, .011, "brass")
    e.k.light(e.point(u, .381, z-.058), "FFAF53", 2.1, radius=.126)


def truss(e, left, right):
    """Two diagonal braces seated between the cable tray and the top chord."""
    mid = (left+right)/2
    run, rise = (right-left)/2-.068, .334
    for sign in SIDES:
        e.beam(mid+sign*run/2, .241, 2.193, hypot(run, rise)+.042, .046, .062,
               "hull_land", .006, pitch=sign*atan2(rise, run))
    e.inset(mid, .244, 2.344, .139, .119, .042, "panel", .022, .005)
    bolt(e.k, e.point(mid, .265, 2.343), e.inboard, .019, "hull_wear")


def frame_post(e, u):
    e.beam(u, .193, 1.197, .102, .087, 2.394, "hull_land", .007)
    e.beam(u, .235, 1.067, .049, .025, 1.567, "hull_iron", .004)
    for z in (.141, 2.021):
        e.beam(u, .238, z, .172, .051, .119, "panel", .007)
        bolt(e.k, e.point(u, .264, z), e.inboard, .021)
    e.beam(u, .222, 2.176, .058, .083, .407, "hull_iron", .007)


def liner(e, a, b, aft):
    """Full pressure lining behind removable equipment and its mounting rails."""
    port = e.index == 8
    if aft:
        # A shared post at the joint of each pair of built-in modules.
        stations = (-5.373, -4.269, -3.091 if port else -3.495, -2.261, -1.237)
    else:
        stations = (1.237, 2.432, 3.694)
    posts = sorted((y-e.a[1])*e.y for y in stations)
    for left, right in zip(posts, posts[1:]):
        mid, w = (left+right)/2, right-left-.055
        e.inset(mid, .177, 1.01, w, 1.818, .049, "hull_iron", .071, .007)
        e.inset(mid, .201, 1.019, w-.125, 1.592, .029, "hull_slate", .043, .005)
        if not port and not aft and left == posts[0]:
            manifold(e, mid, w)
        elif not port and aft and left == posts[0]:
            exchanger(e, mid, 1.72, .517, 4)
        truss(e, left, right)
    for u in posts:
        frame_post(e, u)
    for z, r, mat in ((2.112, .028, "copper"), (2.236, .032, "rubber")):
        e.k.rod(e.point(posts[0], .19, z), e.point(posts[-1], .19, z), r, mat)
    for z, h, mat in ((.076, .152, "panel"), (.574, .061, "hull_land"),
                      (1.97, .085, "hull_iron"), (2.376, .075, "hull_land")):
        e.beam((a+b)/2, .194, z, b-a-.17, .076, h, mat, .007)
    if not port and aft:
        cargo_light(e, posts[1])
    elif port and not aft:
        task_light(e, posts[-1])


def blanket(e, a, b, bottom, height):
    """Thermal wrap quilted over the upper feed line, with tension bands."""
    count = max(3, round((b - a) / .194))
    dim = (b - a) / count
    # Gather the fabric between neighboring lobes, sharing the seam rings.
    loops = []
    z = bottom + height / 2
    for i in range(count):
        u = a + (i + .5) * dim
        for delta, fullness in ((-.5, .87), (-.245, 1.024), (.245, 1), (.5, .87)):
            if i and delta == -.5:
                continue
            ring = []
            for j in range(8):
                angle = (j + .5) * pi / 4
                d = -.037 + .077 * fullness * cos(angle)
                v = z + height * .524 * fullness * sin(angle)
                ring.append(e.point(u + delta * dim, d, v))
            loops.append(ring)
    loft(e.k, loops, "hull_foil")
    for i in range(0, count + 1, 2):
        u = a + dim * i
        e.beam(u, -.076, bottom + height / 2, .044, .099, height + .032, "hull_iron", .008)


def valve(e, u, z):
    k = e.k
    p = e.point(u, -.08, z)
    k.cyl(p, .086, .174, "hull_oxide", axis=e.tangent, n=12, bevel=.006)
    k.cyl(p, .057, .204, "brass", axis=e.normal, n=12)
    center = e.point(u, -.177, z)
    k.ring(center, .132, .017, "paint", axis=e.normal, n=24, m=6)
    for i in range(4):
        t = i * pi / 2 + .283
        k.rod(center, e.point(u+.127*cos(t), -.177, z+.127*sin(t)), .011, "brass", n=6)
    bolt(k, e.point(u, -.183, z), e.normal, .03, seat=False)


def pipe_run(e, a, b, aft):
    """Twin return lines stand off the insulation on a common saddle."""
    k, mid = e.k, (a+b)/2
    blanket(e, a+.277, b-.277, 1.751, .262)
    lines = ((2.078, 1.646, .066, "steel"), (1.488, 1.384, .051, "copper"),
             (1.316, 1.212, .043, "copper"))
    for z, inlet, r, mat in lines:
        path = [(a, .066, inlet), (a, -.084, inlet), (a+.149, -.084, inlet),
                (a+.349, -.084, z), (b-.349, -.084, z), (b-.149, -.084, inlet),
                (b, -.084, inlet), (b, .066, inlet)]
        k.pipe(elbows([e.point(*p) for p in path], .084), r, mat, n=12)
        for u in (a + .382, b - .382):
            p = e.point(u, -.084, z)
            k.cyl(p, r + .014, .121, "hull_iron", axis=e.tangent, n=12)
            k.cyl(p, r + .019, .039, "brass", axis=e.tangent, n=12)
    for u in (a, b):
        e.inset(u, -.039, 1.391, .194, .726, .129, "armor", .051, .007)
    if aft:
        valve(e, mid, 1.488)
        for u in (mid - .373, mid + .373):
            e.beam(u, -.076, 1.419, .089, .163, .331, "panel", .011)
            e.beam(u, -.079, 2.065, .076, .166, .209, "hull_iron", .008)
            bolt(k, e.point(u, -.159, 1.419), e.normal, .021)
    else:
        e.inset(mid, -.093, 1.412, .464, .406, .139, "panel", .073, .011)
        e.inset(mid, -.167, 1.412, .371, .225, .021, "basalt", .037)
        for j in range(4):
            e.beam(mid, -.188, 1.343 + j * .046, .316, .024, .021, "hull_iron")


def access_cover(e, u, width, label):
    """Exterior hinged inspection panel below the pipe bed."""
    k = e.k
    e.inset(u, -.032, .642, width, .876, .086, "hull_iron", .093, .009)
    e.inset(u, -.077, .641, width-.108, .748, .023, "black", .072, .004)
    e.inset(u, -.086, .641, width-.138, .721, .046, "armor", .058, .007)
    for dx in (-1, 1):
        x = u + dx * (width / 2 - .155)
        k.cyl(e.point(x, -.119, .993), .029, .132, "hull_wear", e.tangent, n=8)
        bolt(k, e.point(x, -.11, .364), e.normal, .022)
    handle = [(u + x, d, .431) for x, d in ((-.137, -.082), (-.137, -.152),
                                            (.137, -.152), (.137, -.082))]
    k.pipe(elbows([e.point(*p) for p in handle], .041), .016, "steel", n=8)
    if label:
        e.stencil(label, u, -.111, .778, .114, "hull_wear")
    else:
        e.inset(u, -.109, .722, width-.349, .264, .026, "rubber", .032)
        for j in range(4):
            e.beam(u, -.135, .634+j*.058, width-.415, .047, .029, "panel", .005)


def lower_fender(e, start, end):
    """A chamfered shoulder between the bottom pan and the exterior racks."""
    width = end - start
    n = 2 if width < 2.5 else 3
    for j in range(n):
        a, b = start+j*width/n+.011, start+(j+1)*width/n-.011
        profile = [(a+.083, -.233), (b-.083, -.233), (b, -.15), (b, .143),
                   (b-.077, .219), (a+.077, .219), (a, .143), (a, -.15)]
        loft(e.k, [[e.point(x, .019, z) for x, z in profile],
                   [e.point(x, -.099-.305*z, z) for x, z in profile]], "hull_slate", .008)
        for side in SIDES:
            u = (a+b)/2 + side*((b-a)/2-.109)
            bolt(e.k, e.point(u, -.13, .099), e.normal, .022)
        if j == n//2:
            e.inset((a+b)/2, -.114, .027, .501, .109, .064, "basalt", .044)
            e.beam((a+b)/2, -.149, .027, .287, .016, .037, "amber", .006)
        else:
            e.beam((a+b)/2, -.136, .096, .332, .021, .039, "hull_land")


def cladding(e, a, b, corner_at_min, aft):
    """Keep the service lines in a recess between the two raised sheer bands."""
    cheek = .811 if aft else .693
    start, end = (a+cheek, b) if corner_at_min else (a, b-cheek)
    u0, u1 = (a, start) if corner_at_min else (end, b)
    scuff_plate(e, u0+.012, u1-.012, .082, 1.214, .062, -.073, True)
    scuff_plate(e, u0+.012, u1-.012, 1.226, 2.465, .147, .091, True)
    lower_fender(e, start, end)
    mid, length = (start+end)/2, end-start
    e.beam(mid, -.026, .117, length, .138, .179, "panel", .013)
    e.beam(mid, -.023, 1.119, length, .119, .082, "hull_iron", .011)
    e.beam(mid, -.019, 2.305, length, .108, .221, "armor", .009)
    e.beam(mid, -.045, 2.456, length, .117, .068, "panel", .008)
    n = 3 if aft else 2
    for i in range(n):
        u, w = start + length * (i + .5) / n, length / n
        access_cover(e, u, w - .085, "01" if i == 0 else "")
        marker(e, u, 2.304, w-.103, .06)
    for i in range(n + 1):
        u = start+.042 + (length-.084) * i / n
        e.beam(u, -.071, .631, .067, .157, 1.177, "panel", .009)
        if i != n:
            e.beam(u+.164, -.071, .973, .438, .106, .057, "panel", .004, pitch=-.692)
    pipe_run(e, start+.135, end-.135, aft)


def side_wall(k, index, aft):
    e = Edge(k, index)
    near = -JOINT if aft else JOINT
    far = -5.5 if aft else 3.8
    door = (near - e.a[1]) * e.y
    corner = 0 if far == e.a[1] else e.length
    a, b = sorted((door, corner))
    strip(e, a, b, 0, .166, 0, 2.432, "basalt")
    # Close the insulation space at the docking face and at each end rib.
    for u in (a + .052, b - .052):
        e.beam(u, .19, 1.208, .104, .1, 2.416, "hull_iron")
    crown(e, a, b)
    liner(e, a, b, aft)
    cladding(e, a, b, corner == a, aft)


def build(k):
    finishes(k)
    build_deck(k)
    bow(k)
    afterbody(k)
    for group, index in (("StarboardWall", 2), ("PortWall", 8)):
        k.group(group)
        side_wall(k, index, False)
        side_wall(k, index, True)
    build_roof(k)
