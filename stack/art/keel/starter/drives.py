"""01 aft powerplants and pressure doors. Coordinates and profiles are in metres."""

from math import atan2, cos, pi, sin

from drives_hatches import build_hatch
from drives_pods import build_pod


class Mount:
    """Local U is right viewed from outside, V is up and D points out of the hull."""

    def __init__(self, k, origin, tangent):
        self.k = k
        self.origin = origin
        self.tx, self.ty = tangent
        self.yaw = atan2(self.ty, self.tx)
        self.axis = (self.ty, -self.tx, 0)

    def point(self, u, v, d):
        x, y, z = self.origin
        return (x + u * self.tx + d * self.ty, y + u * self.ty - d * self.tx, z + v)

    def polar(self, angle, r, d):
        """Angles increase clockwise from twelve o'clock."""
        return self.point(r * sin(angle), r * cos(angle), d)

    def block(self, pos, size, material, bevel=0, cut=0, angle=0):
        self.k.box(self.point(*pos), size, material, bevel=bevel, cut=cut,
                   rot=(pi / 2, angle, self.yaw), segments=1)

    def saddle(self, a, r, d, size, material, bevel=0, cut=0):
        self.block((r * sin(a), r * cos(a), d), size, material, bevel, cut, angle=a)

    def disk(self, pos, radius, length, material, n=24, bevel=0):
        self.k.cyl(self.point(*pos), radius, length, material, axis=self.axis, n=n, bevel=bevel)

    def stud(self, pos, radius=.019, material='steel', direction=1):
        u, v, d = pos
        self.disk((u, v, d), radius * 1.32, .007, 'basalt', n=10)
        self.disk((u, v, d + direction * .008), radius, .013, material, n=6)

    def radial(self, a, r, d, radius, length, material, n=8):
        axis = (sin(a) * self.tx, sin(a) * self.ty, cos(a))
        self.k.cyl(self.polar(a, r, d), radius, length, material, axis=axis, n=n)

    def band(self, profile, material, n=64):
        """A closed profile in (depth, radius), travelling outwards on the outside."""
        self.k.lathe(self.origin, self.axis, profile, material, n=n, closed=True)

    def seal(self, d):
        # Circumscribe the clear 2.10 m circle. At the cardinal directions the
        # flats touch the nominal bore, including the 90 mm sill at six o'clock.
        n = 96
        bore = 1.05 / cos(pi / n)
        profile = [(d - .009, 1.056), (d + .009, 1.056),
                   (d + .009, bore), (d - .009, bore)]
        loops = [[self.polar((2 * i + 1) * pi / n, r, offset) for offset, r in profile]
                 for i in range(n)]
        self.sweep(loops, 'rubber')

    def sector(self, angle, width, profile, material, steps=5):
        loops = []
        for i in range(steps + 1):
            a = angle + width * (i / steps - .5)
            loops.append([self.polar(a, r, d) for d, r in profile])
        self.sweep(loops, material, capped=True)

    def sweep(self, loops, material, capped=False):
        """Stitch clockwise sections, with end caps for an incomplete revolution."""
        stride = len(loops[0])
        vertices = [p for row in loops for p in row]
        faces = []
        for i in range(len(loops) - int(capped)):
            start, end = i * stride, (i + 1) % len(loops) * stride
            for j in range(stride):
                after = (j + 1) % stride
                faces.append((start + j, start + after, end + after, end + j))
        if capped:
            faces.append(tuple(reversed(range(stride))))
            faces.append(tuple(range(len(vertices) - stride, len(vertices))))
        self.k.mesh(vertices, faces, material)


def build(k):
    k.finish('plugSteel', '726f6b', metal=.65, rough=.41)
    k.finish('podAnnealed', '4b4750', metal=.77, rough=.36)
    k.finish('podLiner', '456397', metal=.71, rough=.39)
    k.finish('podIon', '2077e0', metal=.4, rough=.41, glow=2.1)
    for side, tag in ((-1, 'L'), (1, 'R')):
        build_pod(Mount(k, (1.69 * side, -6., .51), (1, 0)), side, tag)
        build_hatch(Mount(k, (2.4 * side, 0, 1.14), (0, side)), tag, thickness=.24)
    build_hatch(Mount(k, (0, -6., 1.14), (1, 0)), 'Aft', thickness=.20)
