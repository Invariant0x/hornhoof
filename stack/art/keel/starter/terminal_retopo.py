"""Rigid terminal sections. Keep the machining loops and discard only hidden stock."""

import bpy

from buried import remove_buried
from overlaps import seat_panels
from realtime import assemblies


def _pane_seams(mesh):
    # A diagonal pane and the returns of its shallow hood can overlap in
    # projection. Cut along the folds, leaving coplanar end caps intact.
    tint = mesh.materials.find("tint")
    adjacent = {}
    for face in mesh.polygons:
        for corner in face.loop_indices:
            edge = mesh.loops[corner].edge_index
            other = adjacent.setdefault(edge, face)
            if tint in (face.material_index, other.material_index) and face.normal.dot(other.normal) < 0.75:
                mesh.edges[edge].use_seam = True


def refine():
    # Join bevel batches first. A neighbour in another hideable section can
    # never cover a hole in this one. Keep the spherical and seal loops intact.
    for name, obj in assemblies(bpy.context.scene).items():
        removed = remove_buried(obj)
        seated, _ = seat_panels(obj, offset=0.00125)
        if name == "G01_Aft":
            _pane_seams(obj.data)
        print(name, "buried triangles", removed, "seated faces", seated, flush=True)


def lantern_pane(k, pos, lo, hi, i):
    """One folded sill, pane and hood with shared edges between their finishes."""
    sill = "iron" if i % 3 else "cold"
    # Outward depth, height, material of the following edge in the section.
    profile = [
        (-0.004, -0.519, sill),
        (0.065, -0.519, sill),
        (0.065, -0.253, sill),
        (0.009, -0.253, "tint"),
    ]
    lit = i % 4 in (0, 3)
    if lit:
        light = "room" if i % 3 else "ice"
        profile.extend(
            [(0.009, 0.045, light), (0.021, 0.045, light), (0.021, 0.129, light), (0.009, 0.129, "tint")]
        )
    profile.extend(
        [
            (0.009, 0.209, "iron"),
            (0.083, 0.209, "iron"),
            (0.083, 0.388, "iron"),
            (0.014, 0.388, "iron"),
            (0.014, 0.349, "tint"),
            (-0.060, 0.349, "tint"),
            (-0.060, -0.496, "tint"),
            (-0.004, -0.496, sill),
        ]
    )
    vertices = [pos(t, d + 0.126 * h, h) for t in (lo, hi) for d, h, _ in profile]
    n = len(profile)
    edges = [(a, a + n, b + n, b) for a, b in zip(range(n), [*range(1, n), 0])]
    # Span each recess explicitly. Triangulating the full outline can produce
    # a hairline triangle along the outward rake at the ends of a light.
    back, top = n - 2, n - 8
    ends = [(0, 1, 2, 3, n - 1), tuple(range(top, top + 5)), (top, top + 4, back - 1)]
    if lit:
        ends.extend([(3, 4, back, n - 1), (4, 5, 6, 7), (4, 7, back - 1, back), (7, top, back - 1)])
    else:
        ends.append((3, top, back - 1, back, n - 1))
    mirrored = [tuple(j + n for j in reversed(face)) for face in ends]
    batch = k.batches[k.current, 0, 0]
    start = len(batch.slots)
    batch.add(vertices, [*edges, *ends, *mirrored], "tint", False)
    for side, (_, _, finish) in enumerate(profile):
        batch.slots[start + side] = batch.materials.setdefault(finish, len(batch.materials))
