"""Cabin fittings. Local +Z is out of an instrument face, local -Y faces the aisle."""

from math import cos, pi, sin, tau

from mathutils import Euler, Matrix, Vector


X = (1, 0, 0)
Y = (0, 1, 0)
Z = (0, 0, 1)
BOTH = (-1, 1)


class Part:
    """Nested rigid frames keep knobs, gaskets and printed marks on their own panel."""

    def __init__(self, k, origin=(0, 0, 0), matrix=None):
        self.k = k
        self.origin = Vector(origin)
        self.m = matrix if matrix is not None else Matrix.Identity(3)
        self.rotation = tuple(self.m.to_euler())

    def point(self, xyz):
        return tuple(self.origin + self.m @ Vector(xyz))

    def axis(self, xyz):
        return tuple(self.m @ Vector(xyz))

    def at(self, origin, pitch=0, yaw=0, roll=0):
        m = Euler((pitch, roll, yaw)).to_matrix()
        return Part(self.k, self.point(origin), self.m @ m)

    def box(self, p, size, mat, bevel=0, cut=0, segments=1):
        # One machined chamfer picks up a clean highlight. Reserve fillets for grips.
        self.k.box(self.point(p), size, mat, bevel=bevel, rot=self.rotation, cut=cut, segments=segments)

    def mark(self, p, w, h, mat):
        """A flat inlay or screen pixel, visible only from the face of its panel."""
        x, y, z = p
        self.faces([(x+a*w*.5, y+b*h*.5, z) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))],
                   [(0, 1, 2, 3)], mat)

    def disc(self, p, r, mat, n=16):
        x, y, z = p
        self.faces([(x+r*cos(i*tau/n), y+r*sin(i*tau/n), z) for i in range(n)],
                   [tuple(range(n))], mat)

    def cyl(self, p, r, h, mat, axis=Z, n=16, bevel=0, r2=None):
        self.k.cyl(self.point(p), r, h, mat, axis=self.axis(axis), n=n, bevel=bevel, r2=r2)

    def ring(self, p, r, w, mat, axis=Z, n=24, m=6):
        self.k.ring(self.point(p), r, w, mat, axis=self.axis(axis), n=n, m=m)

    def spin(self, p, profile, mat, axis=Z, n=20, closed=False):
        self.k.lathe(self.point(p), self.axis(axis), profile, mat, n=n, closed=closed)

    def ball(self, p, radii, mat, n=16, rings=10):
        self.k.ball(self.point(p), radii, mat, n=n, rings=rings, rot=self.rotation)

    def pipe(self, path, r, mat, n=8):
        self.k.pipe([self.point(p) for p in path], r, mat, n=n)

    def faces(self, vertices, faces, mat, smooth=False, bevel=0):
        self.k.mesh([self.point(v) for v in vertices], faces, mat, bevel=bevel, smooth=smooth)

    def label(self, s, p, size, mat="ink"):
        self.k.text(s, self.point(p), size, mat, rot=self.rotation)

    def screw(self, x, y, z, r=.011):
        self.cyl((x, y, z), r, .006, "steel", n=6)
        self.mark((x, y, z+.0035), r*1.45, r*.42, "black")


def polar(angle, r, z):
    return (r * cos(angle), r * sin(angle), z)


def arc(f, r, w, z, mat, start=0, length=tau, n=36):
    """Etched or illuminated graduations printed on a flat instrument glass."""
    verts = [polar(start + i * length / n, radius, z)
             for i in range(n + 1) for radius in (r - w * .5, r + w * .5)]
    f.faces(verts, [(i, i+1, i+3, i+2) for i in range(0, 2*n, 2)], mat)


def surface(f, rows, mat, caps=True, smooth=True, bevel=0):
    """Join successive CCW profiles, preserving the two open ends for cuffs or piping."""
    n = len(rows[0])
    count = len(rows) * n
    faces = [(i + j, i + (j+1) % n, i + (j+1) % n + n, i + j + n)
             for i in range(0, count-n, n) for j in range(n)]
    if caps:
        faces.extend([tuple(reversed(range(n))), tuple(range(count-n, count))])
    f.faces([p for row in rows for p in row], faces, mat, smooth=smooth, bevel=bevel)


def seal(v, power):
    return abs(v) ** power * (-1 if v < 0 else 1)


def oval(x, y, z, rx, ry, power=.6, n=20):
    return [(x + rx * seal(cos(i * tau/n), power), y + ry * seal(sin(i * tau/n), power), z)
            for i in range(n)]


def cushion(f, profiles, mat, power=.6, n=20):
    surface(f, [oval(*row, power=power, n=n) for row in profiles], mat)


def band(f, path, width, thick, mat):
    """Flat woven belt following a path in the local YZ plane."""
    pts = [Vector(p) for p in path]
    rows = []
    for i, p in enumerate(pts):
        d = (pts[min(i+1, len(pts)-1)] - pts[max(i-1, 0)]).normalized()
        b = d.cross(Vector(X)).normalized() * (thick * .5)
        a = b.cross(d).normalized() * (width * .5)
        rows.append([p-a-b, p+a-b, p+a+b, p-a+b])
    surface(f, rows, mat, smooth=False)


def buckle(f, w=.065, h=.075, mat="brass"):
    """Twin-slot harness fitting on a band running along local Y."""
    for s in BOTH:
        f.box((s*w*.5, 0, 0), (.009, h+.006, .011), mat, .002, segments=1)
    for i in (-1, 0, 1):
        f.box((0, i*h*.5, .003), (w, .010, .012), mat, .002, segments=1)


def pull(f, width, mat="brass", depth=.048):
    """Captive fold-down handle and pivot clevises on a local XY surface."""
    w = width * .5
    for s in BOTH:
        f.box((s*w, 0, .011), (.041, .069, .031), "armor", .006)
        f.cyl((s*w, 0, .026), .014, .045, "steel", X, n=10)
    f.pipe([(-w, 0, .022), (-w, 0, depth-.012), (.012-w, 0, depth),
            (w-.012, 0, depth), (w, 0, depth-.012), (w, 0, .022)], .010, mat)
    f.cyl((0, 0, depth), .014, width*.72, "rubber", X, n=12)


def meter(f, r, angle):
    """Oil-filled analogue gauge. Zero at eight o'clock, redline at four."""
    f.spin((0, 0, 0), [(-.004, r), (.018, r), (.023, r*.94), (.023, r*.86)], "steel", n=20)
    f.disc((0, 0, .022), r*.92, "black", n=20)
    arc(f, r*.74, r*.07, .023, "brass", -.72, pi+1.44, 18)
    arc(f, r*.69, r*.15, .0234, "red", -.70, .58, 5)
    for i in range(11):
        arm = f.at((0, 0, 0), yaw=-.72 + i*(pi+1.44)/10)
        arm.mark((r*.66, 0, .024), r*(.27 if i % 2 == 0 else .13), r*.076, "ink")
    f.at((0, 0, 0), yaw=angle).mark((r*.27, 0, .025), r*.89, r*.09, "phosphor")
    f.disc((0, 0, .026), r*.127, "brass", n=8)
    f.mark((0, -r*.46, .023), r*.52, r*.083, "steel")
