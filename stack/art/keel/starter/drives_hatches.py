"""Pressure bulkheads, captive locking dogs and removable docking plugs for 01."""

from math import acos, atan2, cos, pi, sin, sqrt, tau


def _bulkhead(h, t):
    # The outside of the web meets the rectangular hull cut exactly. Only the
    # inside is circular. Using matching loop counts keeps both reveals watertight.
    sections = []
    for i in range(96):
        u, v = sin(i * tau / 96), cos(i * tau / 96)
        scale = 1 / max(abs(u), abs(v))
        x = 1.13 * u * scale
        z = (1.346 if v > 0 else 1.14) * v * scale
        sections.append([h.point(x, z, -t), h.point(x, z, 0),
                         h.point(1.104 * u, 1.104 * v, 0),
                         h.point(1.104 * u, 1.104 * v, -t)])
    h.sweep(sections, 'armor')
    h.band([(-t - .018, 1.109), (-t - .009, 1.119), (-t + .004, 1.119),
            (-t + .01, 1.106), (-.006, 1.106), (-.001, 1.101),
            (-.001, 1.063), (-.014, 1.054), (-t - .008, 1.054),
            (-t - .018, 1.06)], 'steel', n=96)
    h.band([(-t - .021, 1.081), (-t - .016, 1.081), (-t - .016, 1.068),
            (-t - .021, 1.068)], 'brass')
    # Replaceable seals stand just proud of the bore liner at the lands.
    for d in (-t + .042, -.04):
        h.seal(d)

    for i in range(16):
        a = tau * (i + .5) / 16
        h.disk((1.096 * sin(a), 1.096 * cos(a), -t - .021), .011, .009, 'basalt', n=6)
    for a in (pi / 4, 3 * pi / 4, -pi / 4, -3 * pi / 4):
        h.saddle(a, 1.231, -t - .008, (.465, .174, .021), 'panel', .004, .031)
        for offset in (-.13, .13):
            h.stud((1.232 * sin(a + offset), 1.232 * cos(a + offset), -t - .019),
                   .016, direction=-1)
    _coaming(h, t)


def _coaming(h, t):
    # Match the cut through the adjoining roof seats. Bolts sit below the lid.
    for d in (-.0875 * t, -.9125 * t):
        h.block((0, 1.371, d), (2.26, .078, .175 * t - .002), 'armor', .005)
    h.block((0, 1.352, -t / 2), (2.26, .021, .275 * t), 'rubber', .004)
    h.block((0, 1.359, -.673 * t), (2.26, .034, .087 * t), 'plugSteel', .003)
    for u in (-.966, -.483, 0, .483, .966):
        width = .174 if abs(u) > .9 else .103
        h.block((u, 1.363, -t / 2), (width, .068, t - .005), 'armor', .005)
        h.block((u, 1.395, -t / 2), (width - .012, .012, t * .64), 'basalt', .003)
        for d in (-.277 * t, -.723 * t):
            h.k.cyl(h.point(u, 1.402, d), .027, .004, 'rubber', n=8)
            h.k.cyl(h.point(u, 1.405, d), .021, .009, 'brass', n=6, r2=.019)
    # Hooded pressure indicator and socket, both on the room side of the reveal.
    h.block((0, 1.237, -t - .009), (.61, .173, .023), 'panel', .007, .038)
    h.block((0, 1.235, -t - .022), (.508, .103, .014), 'black', .004, .016)
    h.block((0, 1.235, -t - .029), (.433, .036, .01), 'amber', .003)
    for u in (-.277, .277):
        h.disk((u, 1.235, -t - .024), .014, .011, 'steel', n=6)


def _slot_angles(radius, offset, half_height, end_r):
    """Sample the outer semicircle and the two small radii of the hand recess."""
    angles = set()
    start = acos(.012 / radius)
    for i in range(37):
        a = start * (i / 18 - 1)
        angles.add(atan2(radius * sin(a), radius * cos(a) - offset))
    for sign in (-1, 1):
        for i in range(11):
            a = pi * i / 10
            angles.add(atan2(sign * (half_height + end_r * sin(a)), end_r * cos(a)))
    angles.add(pi)
    return sorted(angles)


def _leaf_outline(radius, offset):
    # Paired rays to the semicircular leaf edge and the obround hand recess.
    half_height, end_r = .156, .068
    for a in _slot_angles(radius, offset, half_height, end_r):
        u, v = cos(a), sin(a)
        outer = sqrt(radius**2 - (offset * v)**2) - offset * u
        if u < 0:
            outer = min(outer, (.012 - offset) / u)
        if abs(v) * end_r < abs(u) * half_height:
            inner = end_r / abs(u)
        else:
            inner = half_height * abs(v) + sqrt(max(0, end_r**2 - (half_height * u)**2))
        yield u, v, outer, inner


def _leaf(h, sign, radius, depth, direction):
    offset = .167
    loops = []
    for u, v, outer, inner in _leaf_outline(radius, offset):
        loop = [(outer, -.054), (outer, -.008), (outer - .009, 0),
                (inner + .008, 0), (inner, -.008), (inner, -.054)]
        loops.append([h.point(sign * (offset + r * u), r * v, depth + direction * d)
                      for r, d in loop])
    h.sweep(loops[::-1] if sign == direction else loops, 'plugSteel')
    _handle(h, sign * offset, depth, direction)


def _handle(h, u, depth, direction):
    # Raised knuckles leave a clear 70 mm behind the rubber grip.
    h.k.cyl(h.point(u, 0, depth), .021, .353, 'steel', n=10)
    h.k.cyl(h.point(u, 0, depth), .026, .222, 'rubber', n=12)
    for s in (-1, 1):
        h.k.cyl(h.point(u, s * .114, depth), .027, .011, 'brass', n=12)
        h.block((u, s * .165, depth - .016 * direction), (.099, .049, .085),
                'armor', .005, .01)
        h.disk((u, s * .165, depth + .028 * direction), .016, .011, 'steel', n=6)
    # Short travel markers on the moving faces point away from the split.
    for s in (-1, 1):
        h.block((1.95 * u, s * .023, depth + .001 * direction),
                (.058, .012, .003), 'paint', angle=s * (.81 if u > 0 else -.81))


def _inside(h, t):
    # The interior pull face is recessed so the handgrips stay inside the wall.
    face = .011 - t
    h.disk((0, 0, .156 - t), 1.052, .081, 'rubber', n=80)
    h.band([(-t - .012, 1.011), (-t + .001, 1.035), (-t + .127, 1.035),
            (-t + .127, .898), (-t + .004, .898), (-t - .012, .916)], 'basalt')
    h.band([(-t - .018, .989), (-t - .011, .997), (-t - .01, .948),
            (-t - .018, .954)], 'steel')
    # The recess behind the twin pulls is deep enough for the gloved grip.
    h.disk((0, 0, face + .115), .912, .033, 'black', n=64)
    for sign in (-1, 1):
        _leaf(h, sign, .895, face, -1)
    for i in range(8):
        a = i * tau / 8
        h.saddle(a, .953, -t - .018, (.115, .185, .028), 'armor', .005, .016)
        h.disk((.964 * sin(a), .964 * cos(a), -t - .030), .024, .008, 'brass', n=6)
        h.saddle(a, .883, -t - .002, (.076, .042, .03), 'steel', .003)
    for side in (-1, 1):
        h.block((side * .065, .653, face - .002), (.083, .044, .006), 'paint')
        h.disk((side * .551, 0, face - .003), .059, .01, 'armor', n=10)
        h.disk((side * .551, 0, face - .009), .033, .009, 'steel', n=6)


def _gussets(h):
    # Four backing plates transfer the flange loads into the square jamb.
    for sx in (-1, 1):
        for sy in (-1, 1):
            height = 1.316 if sy > 0 else 1.096
            outline = [(.485, .96), (.961, .48), (1.096, .48), (1.096, height - .085),
                       (1.011, height), (.47, height), (.392, height - .076)]
            points = [h.point(sx * u, sy * v, d)
                      for d in (-.006, .039) for u, v in outline[::sx * sy]]
            n = len(outline)
            faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))]
            faces.extend((i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n))
            h.k.mesh(points, faces, 'panel', bevel=.009, segments=1)
            a = atan2(sx, sy)
            h.saddle(a, 1.212, .055, (.416, .107, .065), 'armor', .007, .019)
            h.saddle(a, 1.212, .088, (.256, .045, .01), 'basalt', .003)
            for u, v in ((.548, height - .066), (1.031, .606), (.975, height - .088)):
                h.stud((u * sx, v * sy, .04), .018, 'brass')
    h.block((0, 1.244, .018), (1.64, .075, .05), 'armor', .006)


def _side_leaf(h, sign, t):
    # A single solid forms both skins. The web between them closes off the
    # paired blind grip pockets and the narrow joint between the two leaves.
    loops = []
    for u, v, outer, inner in _leaf_outline(.928, .167):
        profile = [(outer - .009, .012), (outer, .021), (outer, t - .021),
                   (outer - .009, t - .012), (inner + .008, t - .012),
                   (inner, t - .02), (inner, .02), (inner + .008, .012)]
        loops.append([h.point(sign * (.167 + r * u), r * v, d - t) for r, d in profile])
    h.sweep(loops[::-1] if sign > 0 else loops, 'panel')


def _pull(h, sign, plane, direction):
    # The grab bar sits 20 mm below the skin. The two feet bear against the web.
    u = sign * .167
    d = plane - direction * .051
    h.k.cyl(h.point(u, 0, d), .016, .351, 'steel', n=10)
    h.k.cyl(h.point(u, 0, d), .019, .225, 'rubber', n=10)
    for s in (-1, 1):
        h.k.cyl(h.point(u, .117 * s, d), .021, .013, 'brass', n=10)
        h.block((u, .16 * s, plane - direction * .07), (.104, .054, .09),
                'armor', .004, .014)
        h.disk((u, .16 * s, plane - direction * .024), .013, .006, 'steel', n=6)
        h.block((sign * .293, s * .025, plane - direction * .011),
                (.055, .013, .005), 'paint', angle=.785 * s * sign)


def _side_fittings(h, plane, direction):
    # All the catches travel in the plane of the door. Only their captive
    # screw heads reach the datum. Nothing projects beyond the shell.
    for i in range(8):
        a = tau * (i + .5) / 8
        h.saddle(a, .958, plane - direction * .009, (.115, .146, .013),
                 'armor', .004, .018)
        h.saddle(a, .902, plane - direction * .007, (.073, .027, .012), 'steel', .003)
        h.disk((.98 * sin(a), .98 * cos(a), plane - direction * .002),
               .019, .004, 'brass', n=6)
    for side in (-1, 1):
        a = side * pi / 2
        h.saddle(a, .992, plane - direction * .008, (.216, .068, .011),
                 'black', .003, .017)
        h.saddle(a, .992, plane - direction * .002, (.131, .012, .003), 'amber')
        d = plane - direction * .011
        h.sector(a, pi - .082, [(d - .002, .851), (d + .002, .851),
                               (d + .002, .839), (d - .002, .839)], 'armor', steps=28)
        h.block((side * .107, .66, d), (.152, .028, .005), 'paint')
        _pull(h, side, plane, direction)


def _side_door(h, t):
    # Two tapered heels seat on the inner shoulders of the fixed seals. The
    # 1.046 m end sections leave 4 mm of radial clearance inside each seal.
    h.band([(.008 - t, 1.046), (.055 - t, 1.046), (.051 - t, 1.052),
            (.057 - t, 1.0526), (-.055, 1.0526), (-.049, 1.052),
            (-.053, 1.046), (-.008, 1.046), (-.005, 1.037), (-.005, .949),
            (-.016, .938), (.016 - t, .938), (.005 - t, .949), (.005 - t, 1.037)],
           'basalt', n=64)
    h.disk((0, 0, -t / 2), .946, .018, 'black', n=64)
    h.block((0, 0, -t / 2), (.029, 1.824, t - .041), 'rubber', .003)
    for sign in (-1, 1):
        _side_leaf(h, sign, t)
    for plane, direction in ((0, 1), (-t, -1)):
        d = plane - direction * .005
        h.band([(d - .002, 1.018), (d + .002, 1.018), (d + .002, .979),
                (d - .002, .979)], 'steel', n=64)
        _side_fittings(h, plane, direction)


def _stern_collar(h):
    # The short flange clears both thrust frames and the external couplers.
    h.band([(-.003, 1.038), (.027, 1.102), (.065, 1.102), (.077, 1.066),
            (.09, .997), (.149, .974), (.202, .89), (.202, .737),
            (-.003, .737)], 'armor')
    h.band([(.078, 1.025), (.111, 1.025), (.126, 1.007),
            (.126, .98), (.078, .98)], 'basalt')
    for index in range(16):
        a = tau * (index + .5) / 16
        h.stud((1.07 * sin(a), 1.07 * cos(a), .066), .017, 'brass')
    h.block((0, 1.204, .057), (.65, .176, .141), 'panel', .011, .037)
    h.block((0, 1.202, .128), (.55, .105, .078), 'basalt', .007, .016)
    h.block((0, 1.199, .169), (.454, .048, .031), 'amber', .006)
    for side in (-1, 1):
        h.stud((side * .298, 1.202, .129), .013, 'steel')
    h.k.light(h.point(0, 1.18, .253), 'ff9b46', 3.6, radius=.16)


def _dogs(h, depth):
    # A captive hinge pin runs through three knuckles on each side. The jaw
    # closes over the leaf. Shorter centre dogs secure the top and bottom seam.
    for s in (-1, 1):
        h.block((s * .819, 0, depth + .027), (.185, .481, .099), 'armor', .008, .036)
        h.block((s * .709, 0, depth + .028), (.258, .144, .057), 'panel', .006, .018)
        h.block((s * .609, 0, depth + .015), (.1, .22, .046), 'armor', .005, .017)
        for v in (-.07, .07):
            h.disk((s * .609, v, depth + .068), .026, .087, 'brass', n=10)
        h.k.cyl(h.point(s * .609, 0, depth + .096), .017, .174, 'steel', n=12)
        h.k.cyl(h.point(s * .819, 0, depth + .094), .032, .538, 'brass', n=12)
        for v, length in ((-.17, .117), (0, .18), (.17, .117)):
            finish = 'steel' if v else 'armor'
            h.k.cyl(h.point(s * .819, v, depth + .094), .057, length, finish, n=12, bevel=.005)
        for v in (-.244, .244):
            h.k.cyl(h.point(s * .819, v, depth + .094), .046, .026, 'basalt', n=6)
        for v in (-.155, .155):
            h.stud((s * .889, v, depth + .078), .013, 'brass')
        h.block((0, s * .772, depth + .018), (.302, .233, .075), 'armor', .007, .022)
        pivot = h.point(0, s * .723, depth + .063)
        h.k.cyl(pivot, .029, .328, 'brass', axis=(h.tx, h.ty, 0), n=10)
        for u in (-.108, 0, .108):
            pin = h.point(u, s * .723, depth + .063)
            h.k.cyl(pin, .044, .085, 'panel' if u else 'steel', axis=(h.tx, h.ty, 0), n=12)
        for u in (-.094, .094):
            h.stud((u, s * .831, depth + .057), .015, 'brass')


def _outside(h, depth):
    h.disk((0, 0, depth - .119), .775, .042, 'black', n=72)
    h.band([(depth - .11, .886), (depth - .025, .886), (depth, .861),
            (depth, .781), (depth - .011, .76), (depth - .11, .76)], 'basalt')
    h.band([(depth - .006, .843), (depth + .012, .841),
            (depth + .012, .802), (depth - .006, .802)], 'steel')
    for sign in (-1, 1):
        _leaf(h, sign, .754, depth, 1)
        h.sector(sign * pi / 2, pi - .058,
                 [(depth - .002, .714), (depth + .003, .714),
                  (depth + .003, .704), (depth - .002, .704)], 'armor', steps=32)
    for i in range(16):
        a = tau * (i + .5) / 16
        h.disk((.674 * sin(a), .674 * cos(a), depth + .001), .011, .007, 'basalt', n=6)
        h.disk((.82 * sin(a), .82 * cos(a), depth + .014), .014, .009, 'brass', n=6)
    _dogs(h, depth)


def build_hatch(h, tag, thickness):
    h.k.group('Hatch' + tag)
    _bulkhead(h, thickness)
    h.k.group('Door' + tag)
    if tag != 'Aft':
        _side_door(h, thickness)
        return

    _inside(h, thickness)
    _gussets(h)
    depth = .22
    start = .138 - thickness
    h.disk((0, 0, (start + .032) / 2), 1.045, .032 - start, 'armor', n=72)
    h.disk((0, 0, (depth - .1) / 2), .815, depth - .148, 'basalt', n=64)
    _stern_collar(h)
    _outside(h, depth)
