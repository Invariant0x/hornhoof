"""Metric parts for the starter. Batch primitives before applying beveled edges."""

from collections import defaultdict
from functools import lru_cache
from math import cos, sin, pi, tau
import bpy
from mathutils import Vector as V, Euler, Matrix

Z = (0.0, 0.0, 1.0)
ZERO = (0.0, 0.0, 0.0)


@lru_cache(maxsize=60)
def circle(n):
    return [(cos(tau * i / n), sin(tau * i / n)) for i in range(n)]


def basis(axis):
    a = V(axis).normalized()
    if a.length < 0.99:
        raise ValueError("zero length axis")
    seed = V(Z) if abs(a.z) < 0.95 else V((0.0, 1.0, 0.0))
    x = seed.cross(a).normalized()
    return a, x, a.cross(x)


def loop(origin, x, y, radius, n):
    return [origin + radius * (u * x + v * y) for u, v in circle(n)]


def sides(n, count, closed=False):
    for i in range(count if closed else count - 1):
        a, b = i * n, ((i + 1) % count) * n
        for j in range(n):
            k = (j + 1) % n
            yield (a + j, a + k, b + k, b + j)


class Batch:
    def __init__(self):
        self.vertices = []
        self.faces = []
        self.slots = []
        self.smooth = []
        self.materials = {}

    def add(self, points, faces, material, smooth):
        offset = len(self.vertices)
        self.vertices.extend(tuple(p) for p in points)
        slot = self.materials.setdefault(material, len(self.materials))
        for i, face in enumerate(faces):
            self.faces.append(tuple(offset + v for v in face))
            self.slots.append(slot)
            self.smooth.append(smooth if isinstance(smooth, bool) else smooth[i])

    def flush(self, group, bevel, segments, palette):
        mesh = bpy.data.meshes.new(group)
        mesh.from_pydata(self.vertices, [], self.faces)
        if mesh.validate():
            raise ValueError(f"invalid topology in {group} with edge radius {bevel}")
        for key in self.materials:
            mesh.materials.append(palette[key])
        mesh.polygons.foreach_set("material_index", self.slots)
        mesh.polygons.foreach_set("use_smooth", self.smooth)
        mesh.update()
        obj = bpy.data.objects.new(group, mesh)
        bpy.context.collection.objects.link(obj)
        obj["assembly"] = group
        if bevel:
            b = obj.modifiers.new("Edge radius", "BEVEL")
            b.limit_method = "ANGLE"
            b.angle_limit = 0.48
            b.width = bevel
            b.segments = max(1, int(segments))
            b.use_clamp_overlap = True
            b.harden_normals = True
            b.affect = "EDGES"
        return obj


class Kit:
    def __init__(self, palette):
        self.palette = palette
        self.group("Hull")
        self.batches = defaultdict(Batch)
        self.labels = []
        self.lights = []

    def finish(self, name, color, metal=0.5, rough=0.4, glow=0, kind="metal"):
        return self.palette.define(name, color, metal, rough, glow, kind)

    def group(self, name):
        self.current = name

    def mesh(self, vertices, faces, mat, bevel=0, smooth=False, segments=2):
        if bevel < 0:
            raise ValueError("negative bevel")
        self.batches[self.current, round(bevel, 5), segments if bevel else 0].add(vertices, faces, mat, smooth)

    def box(self, pos, size, mat, bevel=0, rot=ZERO, cut=0, segments=2):
        x, y, z = (a * 0.5 for a in size)
        if min(x, y, z) <= 0:
            raise ValueError(f"empty part {self.current} {size}")
        if cut:
            c = min(cut, x * 0.97, y * 0.97)
            # A fillet must fit into both the cut and the residual straight edge.
            bevel = min(bevel, 0.92 * (min(x, y) - c), 0.65 * c)
            outline = [
                (-x + c, -y),
                (x - c, -y),
                (x, -y + c),
                (x, y - c),
                (x - c, y),
                (-x + c, y),
                (-x, y - c),
                (-x, -y + c),
            ]
        else:
            outline = [(-x, -y), (x, -y), (x, y), (-x, y)]
        m = rot if isinstance(rot, Matrix) else Euler(rot, "XYZ").to_matrix()
        p = V(pos)
        pts = [p + m @ V((u, v, w)) for w in (-z, z) for u, v in outline]
        self._solid(pts, len(outline), mat, min(bevel, 0.92 * min(x, y, z)), segments)

    def _solid(self, pts, n, mat, bevel, segments=2):
        faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n)), *sides(n, 2)]
        self.mesh(pts, faces, mat, bevel, False, segments)

    def panel(self, points, z0, z1, mat, bevel=0):
        points = [(float(p[0]), float(p[1])) for p in points]
        if sum(p[0] * q[1] - p[1] * q[0] for p, q in zip(points, points[1:] + points[:1])) < 0:
            points.reverse()
        lo, hi = sorted((z0, z1))
        self._solid(
            [(x, y, z) for z in (lo, hi) for x, y in points], len(points), mat, min(bevel, (hi - lo) * 0.45)
        )

    def cyl(self, pos, radius, length, mat, axis=Z, n=24, bevel=0, r2=None):
        start = V(pos)
        a, x, y = basis(axis)
        h = length * 0.5
        top = radius if r2 is None else r2
        if min(radius, top) <= 0:
            self.lathe(pos, axis, [(-h, 0), (-h, radius), (h, top), (h, 0)], mat, n)
            return
        pts = loop(start - a * h, x, y, radius, n) + loop(start + a * h, x, y, top, n)
        faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n)), *sides(n, 2)]
        self.mesh(
            pts, faces, mat, min(bevel, h * 0.92, radius * 0.7, top * 0.7), [False, False] + [n >= 10] * n
        )

    def rod(self, start, end, radius, mat, n=10):
        p, q = V(start), V(end)
        if (q - p).length > 1e-6:
            self.cyl((p + q) * 0.5, radius, (q - p).length, mat, q - p, n)

    def lathe(self, pos, axis, profile, mat, n=48, closed=False):
        o = V(pos)
        a, x, y = basis(axis)
        prof = list(profile)
        if prof[0] == prof[-1]:
            prof.pop()
            closed = True
        pts, indices, faces, sm = [], [], [], []
        for u, r in prof:
            c = o + u * a
            if r < 1e-7:
                indices.append([len(pts)] * n)
                pts.append(c)
            else:
                indices.append(list(range(len(pts), len(pts) + n)))
                pts.extend(loop(c, x, y, r, n))
        for i in range(len(prof) if closed else len(prof) - 1):
            j = (i + 1) % len(prof)
            if prof[i] == prof[j]:
                continue
            p, q = indices[i], indices[j]
            for s in range(n):
                t = (s + 1) % n
                face = tuple(dict.fromkeys([p[s], p[t], q[t], q[s]]))
                if len(face) < 3:
                    continue
                faces.append(face)
                sm.append(n >= 10 and abs(prof[j][0] - prof[i][0]) > 1e-7)
        self.mesh(pts, faces, mat, smooth=sm)

    def ring(self, pos, major, minor, mat, axis=Z, n=40, m=8):
        a, x, y = basis(axis)
        c = V(pos)
        pts = []
        for u, v in circle(n):
            b = u * x + v * y
            for h, t in circle(m):
                pts.append(c + b * (major + minor * h) + a * (minor * t))
        self.mesh(pts, [face[::-1] for face in sides(m, n, True)], mat, smooth=True)

    def ball(self, pos, radii, mat, n=20, rings=12, rot=ZERO):
        p = V(pos)
        mtx = rot if isinstance(rot, Matrix) else Euler(rot, "XYZ").to_matrix()
        rx, ry, rz = radii
        pts = []
        for j in range(1, rings):
            a = pi * (j / rings - 0.5)
            pts.extend(p + mtx @ V((u * rx * cos(a), v * ry * cos(a), rz * sin(a))) for u, v in circle(n))
        end = len(pts)
        pts.extend(p + mtx @ V((0, 0, z)) for z in (-rz, rz))
        faces = list(sides(n, rings - 1))
        for i in range(n):
            j = (i + 1) % n
            faces.extend([(end, j, i), (end - n + i, end - n + j, end + 1)])
        self.mesh(pts, faces, mat, smooth=True)

    def pipe(self, points, radius, mat, n=10):
        path = []
        for p in points:
            q = V(p)
            if not path or (path[-1] - q).length > 1e-6:
                path.append(q)
        if len(path) < 2:
            return
        tangent, x, y = basis(path[1] - path[0])
        pts = []
        for j, c in enumerate(path):
            u = (c - path[max(0, j - 1)]).normalized()
            v = (path[min(len(path) - 1, j + 1)] - c).normalized()
            direction = (u + v).normalized()
            if direction.length < 0.001:
                direction = tangent
            x = tangent.rotation_difference(direction) @ x
            tangent = direction
            y = tangent.cross(x)
            pts.extend(loop(c, x, y, radius, n))
        self.mesh(pts, list(sides(n, len(path))), mat, smooth=True)

    def text(self, label, pos, size, mat, rot=ZERO, align="CENTER"):
        self.labels.append((self.current, str(label), pos, size, mat, rot, align))

    def light(self, pos, color, power, radius=0.15):
        self.lights.append((self.current, pos, color, power, radius))

    def finish_geometry(self):
        from materials import linear

        for args, batch in self.batches.items():
            if batch.faces:
                batch.flush(*args, self.palette)
        self.batches.clear()
        for group, label, pos, size, mat, rot, align in self.labels:
            curve = bpy.data.curves.new("Etched label", "FONT")
            curve.body = label
            curve.align_x = align
            curve.align_y = "CENTER"
            curve.size = size
            curve.resolution_u = 2
            curve.materials.append(self.palette[mat])
            obj = bpy.data.objects.new(group, curve)
            obj["assembly"] = group
            obj["label"] = True
            obj.location = pos
            obj.rotation_euler = rot.to_euler() if isinstance(rot, Matrix) else rot
            bpy.context.collection.objects.link(obj)
        for group, pos, color, power, radius in self.lights:
            light = bpy.data.lights.new(group + " light", "POINT")
            light.energy = power
            light.color = linear(color)
            light.shadow_soft_size = radius
            obj = bpy.data.objects.new(group + " light", light)
            obj["assembly"] = group
            obj.location = pos
            bpy.context.collection.objects.link(obj)
        bpy.context.view_layer.update()
        objects = [o for o in bpy.context.scene.objects if o.type in {"MESH", "FONT"}]
        for obj in objects:
            obj.select_set(True)
        if objects:
            bpy.context.view_layer.objects.active = objects[0]
            bpy.ops.object.convert(target="MESH")
            bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        bpy.context.view_layer.update()
