"""Fit coplanar trim to rigid panels before UV unwrapping, in Blender metres."""

from collections import defaultdict
from mathutils import Vector
from mathutils.bvhtree import BVHTree


def _overlap(a, b, normal):
    """Positive shared area. Lines along a common edge are intended joins."""
    for row, other in ((a, b), (b, a)):
        for i, p in enumerate(row):
            axis = normal.cross(row[i - 1] - p)
            if axis.length_squared < 1e-16:
                return False
            axis.normalize()
            if min(axis.dot(q - p) for q in other) >= -0.000002:
                return False
    return True


def _nearby(tree, points, indices, tolerance):
    # BVHTree.overlap alone omits coplanar triangles. Sample the centre of the
    # smaller patch and the regions near all three corners from both sides.
    for i, (a, b, c) in enumerate(indices):
        centre = (points[a] + points[b] + points[c]) / 3
        tested = set()
        for v in (centre, *(centre.lerp(points[k], 0.6) for k in (a, b, c))):
            for _, _, j, _ in tree.find_nearest_range(v, tolerance):
                if j != i and j not in tested:
                    tested.add(j)
                    yield i, j


def _contacts(mesh, tolerance):
    """Same-facing surfaces on separate islands, never the two sides of a sheet."""
    points = [v.co.copy() for v in mesh.vertices]
    mesh.calc_loop_triangles()
    triangles = list(mesh.loop_triangles)
    indices = [tuple(t.vertices) for t in triangles]
    tree = BVHTree.FromPolygons(points, indices, all_triangles=True, epsilon=tolerance)
    pairs = set()
    for i, j in _nearby(tree, points, indices, tolerance):
        if not set(indices[i]).isdisjoint(indices[j]):
            continue
        left, right = triangles[i], triangles[j]
        normal = left.normal
        if normal.dot(right.normal) < 0.99999:
            continue
        key = tuple(sorted((left.polygon_index, right.polygon_index)))
        if key[0] == key[1] or key in pairs:
            continue
        a, b = [[points[v] for v in indices[k]] for k in (i, j)]
        if any(abs((v - a[0]).dot(normal)) > tolerance for v in b):
            continue
        if _overlap(a, b, normal):
            pairs.add(key)
    return pairs


def seat_panels(obj, offset=0.0006, recess=True):
    """Give a flush insert a physical seat without moving a whole assembly.

    A larger sheet keeps its datum. A smaller conflicting plate gets the next
    vacant depth. A corner shared by several faces moves once per direction.
    """
    if not 0 < offset < 0.005:
        raise ValueError("Panel offset must be positive and below 5 mm")
    mesh = obj.data
    contacts = defaultdict(set)
    for a, b in _contacts(mesh, min(0.00009, offset / 3)):
        contacts[a].add(b)
        contacts[b].add(a)
    faces = mesh.polygons
    depth, shifts = {}, defaultdict(dict)
    for index in sorted(contacts, key=lambda i: (-faces[i].area, i)):
        occupied = {depth[j] for j in contacts[index] if j in depth}
        level = next(i for i in range(len(occupied) + 1) if i not in occupied)
        depth[index] = level
        if not level:
            continue
        face = faces[index]
        axis = tuple(round(x, 4) for x in face.normal)
        for v in face.vertices:
            shifts[v][axis] = max(shifts[v].get(axis, 0), level)
    for v, choices in shifts.items():
        displacement = sum((Vector(axis) * level for axis, level in choices.items()), Vector())
        mesh.vertices[v].co += displacement * (-offset if recess else offset)
    if shifts:
        mesh.update()
    return sum(bool(level) for level in depth.values()), len(shifts)
