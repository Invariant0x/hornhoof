"""Inset steel grating panels over the pressure pan of cabin 01."""

from math import cos, sin, tau

from mathutils import Vector
from mathutils.geometry import delaunay_2d_cdt

from shell_parts import DOWN, SIDES, band, bolt, direction, halfplane, loft, rectangle, rim


def belly(k):
    k.group("Hull")
    loft(k, [[(x, y, z) for x, y in rim(d)] for d, z in (
        (.32, -.455), (.14, -.426), (.015, -.299), (0, -.23), (0, -.079)
    )], "armor", .016)
    # Seam between the impact skin and the pressure pan. Flanges turn the
    # corners as a continuous band including beneath the three door openings.
    band(k, -.016, .029, -.25, -.192, "panel", .009)
    band(k, -.006, .245, -.108, 0, "basalt", .005)

    lower = rim(.33)
    bays = (-5.63, -4.27, -2.61, -1.1, 1.1, 2.49, 3.72, 4.81, 5.64)
    for j, (a, b) in enumerate(zip(bays, bays[1:])):
        segment = halfplane(halfplane(lower, 0, 1, a + .009), 0, -1, -b + .009)
        for side in SIDES:
            plate = halfplane(segment, side, 0, .308)
            k.panel(plate, -.494, -.444, "armor" if j % 3 else "hull_iron", bevel=.011)
            for y in (a + .084, b - .084):
                bolt(k, (side * .397, y, -.494), DOWN, .023, seat=False)
                if j < 6:
                    # Follow the mitred stern instead of placing a fastener outside its plate.
                    x = 1.85 if j == 0 and y < -5.5 else 1.925
                    bolt(k, (side * x, y, -.494), DOWN, .023, seat=False)
        k.box((0, (a+b)/2, -.48), (.557, b-a-.029, .077), "panel", .012, cut=.065)
        for side in SIDES:
            k.box((.19 * side, (a+b)/2, -.519), (.026, b-a-.165, .002), "armor")

    for side in SIDES:
        skids(k, side)


def skids(k, side):
    """Ventral bump rails, shield plates and underside position lights."""
    for y in (-4.94, 3.06):
        x = side * 1.18
        k.box((x, y, -.499), (.914, .897, .021), "black", cut=.088)
        for i in range(8):
            k.box((x, y + (i - 3.5) * .094, -.51), (.794, .046, .019), "panel")
        for sign in SIDES:
            k.box((x + .428 * sign, y, -.513), (.033, .74, .013), "steel")
    for y in (-3.88, 1.401):
        k.box((1.169 * side, y, -.499), (1.59, .133, .029), "basalt", .006)
        k.box((1.169 * side, y, -.515), (1.23, .036, .008), "brass")
        k.box((1.68 * side, y, -.519), (.091, .051, .002), "amber")

    # Replaceable rub strips keep the bottom plates clear of handling gear.
    for a, b in ((-5.18, -3.952), (-3.8, -1.202), (-1.16, 1.26), (1.53, 3.682)):
        x, y = 1.787*side, (a+b)/2
        k.box((x, y, -.502), (.184, b-a, .032), "hull_land", cut=.052)
        k.box((x, y, -.516), (.084, b-a-.126, .008), "basalt")
        for yy in (a+.124, b-.124):
            k.box((x, yy, -.507), (.224, .079, .023), "hull_wear")
    for y in (-2.48, .023):
        k.box((side*1.02, y, -.499), (.984, 1.47, .024), "black", cut=.173)
        k.box((side*1.02, y, -.508), (.911, 1.39, .015), "hull_iron", cut=.163)
        for sign in SIDES:
            k.box((side*1.02, y + sign*.452, -.515), (.623, .079, .009),
                  "panel", rot=(0, 0, sign*side*.354), cut=.017)
            k.box((side*1.02, y + sign*.095, -.515), (.359, .055, .01), "rubber")


# Small butt joints follow the floor beams, independent of the doors and
# removable furniture. The finish is continuously projected in ship space.
SHEETS = (
    (-3.597, (-.943, .732)),
    (-2.192, (-.352, 1.141)),
    (-.707, (.189,)),
    (1.179, (-.848, .837)),
    (2.978, (-.344, 1.09)),
    (4.432, (-1.068, .786)),
    (5.87, (.214,)),
)
HATCH = (-.12, -4.35)


def chamfer(path, width):
    """Offset each edge to the left, including the clockwise rim of a bore."""
    shape = []
    for i, point in enumerate(path):
        ax, ay = direction(path[i-1], point)
        bx, by = direction(point, path[(i+1) % len(path)])
        shift = width / (1 + ax*bx + ay*by)
        shape.append((point[0] - shift*(ay+by), point[1] + shift*(ax+bx)))
    return shape


def machined(k, contour, cutouts, bottom, top, mat, bevel):
    """Triangulate each cap after cutting its lip, so long triangles near
    adjacent sockets cannot flip when an automatic bevel moves a corner.
    """
    paths = [contour, *(hole[::-1] for hole in cutouts)]
    lips = [chamfer(path, bevel) for path in paths]
    n = sum(map(len, paths))

    def cap(loops):
        # Delaunay diagonals keep the long, nearly collinear strips by the
        # sockets from folding over when positions and UVs are quantised.
        points = [Vector(pair) for path in loops for pair in path]
        rings, base = [], 0
        for path in loops:
            ring = list(range(base, base + len(path)))
            rings.append(ring if not base else ring[::-1])
            base += len(path)
        _, _, tris, original, _, owners = delaunay_2d_cdt(points, [], rings, 1, 1e-7)
        if len(original) != len(points) or any(len(row) != 1 for row in original):
            raise ValueError("Crossed or coincident edges in a cut panel")
        cap_faces = [
            tuple(original[i][0] for i in tri)
            for tri, ids in zip(tris, owners) if ids == [0]
        ]
        if len(cap_faces) != len(points) + 2 * len(cutouts) - 2:
            raise ValueError("Cut panel did not keep every socket")
        return cap_faces

    faces = [tuple(reversed(tri)) for tri in cap(paths)]
    faces.extend(tuple(i + 2*n for i in tri) for tri in cap(lips))
    start = 0
    for path in paths:
        for j in range(len(path)):
            a, b = start+j, start+(j+1) % len(path)
            faces.append((a, b, b+n, a+n))
            faces.append((a+n, b+n, b+2*n, a+2*n))
        start += len(path)
    verts = [(x, y, h) for h, loops in ((bottom, paths), (top-bevel, paths), (top, lips))
             for path in loops for x, y in path]
    k.mesh(verts, faces, mat)


def captive(k, x, y):
    """Countersunk fastener and hex socket, both below tread height."""
    k.cyl((x, y, -.011), .018, .019, "hull_land", n=12, r2=.017)
    k.cyl((x, y, -.002), .012, .0024, "hull_wear", n=6)
    k.cyl((x, y, -.001), .0055, .001, "black", n=6)
    return [(x + .022*cos(j*tau/10), y + .022*sin(j*tau/10)) for j in range(10)]


def cover(width, cut):
    x, y = HATCH
    h = width/2
    return rectangle(x-h, y-h, x+h, y+h, cut)


def hinges(k):
    x, y = HATCH
    axis = (1, 0, 0)
    recesses = []
    for side in SIDES:
        u, v = x+side*.228, y-.384
        # The leaf enters its own pocket in the lid. The pin and keeper
        # remain captive in the stationary rim while the cover is lifted.
        recesses.append(rectangle(u-.044, y-.339, u+.044, y-.229, .008))
        k.box((u, y-.306, -.017), (.076, .151, .023), "hull_wear", .003, cut=.008)
        k.cyl((u, y-.266, -.006), .017, .009, "hull_oxide", n=6)
        k.cyl((u, v, -.022), .013, .163, "hull_oxide", axis=axis, n=10)
        k.cyl((u, v, -.022), .021, .076, "hull_wear", axis=axis, n=12, bevel=.002)
        for s in SIDES:
            k.cyl((u+s*.062, v, -.022), .02, .038, "panel", axis=axis, n=10)
            k.box((u+s*.062, v-.022, -.014), (.037, .044, .021), "hull_land", cut=.004)
    return recesses


def inspection_lid(k):
    x, y = HATCH
    # The skirt carries the hinge pins and six captive lugs. Nothing protrudes
    # above the walking plane when the flat pull is nested in its pocket.
    machined(k, cover(.864, .066), [cover(.712, .039)],
             -.057, -.009, "hull_wear", .003)
    k.box((x, y, -.04), (.722, .722, .049), "rubber", cut=.041)
    for side in SIDES:
        for dy in (-.242, .024, .244):
            bolt(k, (x+side*.394, y+dy, -.0095), r=.021, mat="hull_land")
    leaves = hinges(k)
    pocket = rectangle(x-.137, y+.137, x+.137, y+.227, .026)
    machined(k, cover(.697, .042), [pocket, *leaves], -.027, 0, "hull_land", .004)
    k.rod((x-.14, y+.182, -.013), (x+.14, y+.182, -.013), .011, "hull_wear", n=12)
    for side in SIDES:
        k.box((x+side*.105, y+.182, -.013), (.034, .062, .022), "panel", .004, cut=.007)


def drain(k, x, y):
    """Short recessed scupper at the water station. All slots have depth."""
    def surround(w, h, cut):
        return rectangle(x-w/2, y-h/2, x+w/2, y+h/2, cut)

    k.panel(surround(.127, 1.063, .029), -.033, -.014, "black")
    openings = []
    for i in range(15):
        v = y + (i-7)*.061
        openings.append(rectangle(x-.039, v-.009, x+.039, v+.009, .006))
    for s in SIDES:
        openings.append(captive(k, x, y+s*.483))
    machined(k, surround(.119, 1.051, .027), openings, -.016, -.0004, "hull_land", .0016)
    return surround(.13, 1.062, .031)


def traction(k, x, y):
    """Shallow, pressed footholds at the three places where crew turn under load."""
    pockets = []
    for s in SIDES:
        for i in range(3):
            v = y+s*(.033+.064*i)
            pocket = rectangle(x-.147, v-.014, x+.147, v+.014, .012)
            pockets.append(pocket)
            inset = rectangle(x-.143, v-.012, x+.143, v+.012, .009)
            k.panel(inset, -.023, -.0027, "hull_deck_grip", bevel=.0016)
    return pockets


def corners(panel, lo, hi, a, b):
    # Clipped corners leave room to pry a single cassette off its backing.
    for x, u in ((lo, 1), (hi, -1)):
        for y, v in ((a, 1), (b, -1)):
            panel = halfplane(panel, u, v, u*x + v*y + .034)
    return panel


def floor_sheets(k):
    k.panel(rim(.213), -.093, -.068, "basalt")
    machined(k, rim(.234), [cover(.852, .061)], -.074, -.018, "basalt", .002)
    top = rim(.247)
    a = -5.88
    for row, (b, joins) in enumerate(SHEETS):
        bay = halfplane(halfplane(top, 0, 1, a+.003), 0, -1, -b+.003)
        for column, (lo, hi) in enumerate(zip((-2.25, *joins), (*joins, 2.25))):
            panel = halfplane(halfplane(bay, 1, 0, lo+.003), -1, 0, -hi+.003)
            panel = corners(panel, lo, hi, a, b)
            cuts = []
            if (row, column) == (0, 1):
                cuts.append(cover(.875, .069))
            if (row, column) == (4, 0):
                cuts.append(drain(k, -1.222, 2.055))
                cuts.extend(traction(k, -.785, 2.076))
            if (row, column) == (1, 1):
                cuts.extend(traction(k, .773, -2.632))
            if row == 3 and column in (0, 2):
                cuts.extend(traction(k, 1.503*(column-1), .083))
            if column < len(joins) and row < len(SHEETS)-1:
                cuts.append(captive(k, hi-.068, b-.068))
            if column and row:
                cuts.append(captive(k, lo+.068, a+.068))
            mat = "hull_deck" if (row+column)%3 else "hull_deck_cold"
            machined(k, panel, cuts, -.028, 0, mat, .003)
        a = b


def build_deck(k):
    k.finish("hull_deck", "494D50", metal=.56, rough=.607)
    k.finish("hull_deck_cold", "454A4F", metal=.58, rough=.625)
    k.finish("hull_deck_grip", "3E4142", metal=.32, rough=.73)
    belly(k)
    k.group("Floor")
    floor_sheets(k)
    inspection_lid(k)
