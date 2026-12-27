"""Trim hidden backs of rigid parts before the ambient-occlusion unwrap.

Only a closed convex solid in the same Blender assembly can hide a face.
All corners, including a short probe along the outward normal, must pass
all its supporting planes. Holes, glass and concavities never act as hulls.
"""

import bmesh
import numpy as np


# Coordinates are metric. Tolerate roundoff in Blender's single-precision
# storage, but never remove a front skin flush with its supporting plate.
_EPS = 0.000006
_PROBE = 0.00011
_MAX_PLANES = 512


def _array(data, prop, dim=1, dtype=np.int32):
    values = np.empty(len(data) * dim, dtype=dtype)
    data.foreach_get(prop, values)
    return values if dim == 1 else values.reshape(-1, dim)


def _islands(mesh):
    parent = list(range(len(mesh.vertices)))

    def root(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    for edge in mesh.edges:
        a, b = edge.vertices
        parent[root(a)] = root(b)
    vertex_group = np.array([root(i) for i in range(len(parent))])
    faces = vertex_group[_array(mesh.loops, "vertex_index")[_array(mesh.polygons, "loop_start")]]
    uses = np.bincount(_array(mesh.loops, "edge_index"), minlength=len(mesh.edges))
    # Open, wire and non-manifold islands do not enclose a volume.
    skip = {vertex_group[mesh.edges[i].vertices[0]] for i in np.flatnonzero(uses != 2)}
    transparent = [
        i
        for i, m in enumerate(mesh.materials)
        if m is None
        or m.get("finish") == "glass"
        or m.surface_render_method == "BLENDED"
        or m.diffuse_color[3] < 1
    ]
    skip.update(faces[np.isin(_array(mesh.polygons, "material_index"), transparent)])
    return vertex_group, faces, skip


def _inside(corners, normals, counts, starts, candidates, planes, distances):
    # Chunks bound the temporary corner × plane matrix for large assemblies.
    lengths = counts[candidates]
    offsets = np.cumsum(lengths) - lengths
    groups = np.repeat(candidates, lengths)
    indices = starts[groups] + np.arange(len(groups)) - np.repeat(offsets, lengths)
    depth = np.empty(len(groups))
    for start in range(0, len(groups), 1024):
        batch = slice(start, start + 1024)
        points = corners[indices[batch]]
        ahead = points + normals[groups[batch]] * _PROBE
        separation = np.maximum(points @ planes.T, ahead @ planes.T) - distances
        depth[batch] = separation.max(axis=1)
    return np.maximum.reduceat(depth, offsets) < _EPS


def _hidden(mesh):
    vertices = _array(mesh.vertices, "co", 3, np.float32).astype(np.float64)
    normals = _array(mesh.polygons, "normal", 3, np.float32).astype(np.float64)
    corners = vertices[_array(mesh.loops, "vertex_index")]
    starts = _array(mesh.polygons, "loop_start")
    counts = _array(mesh.polygons, "loop_total")
    lo = np.minimum.reduceat(corners, starts, axis=0)
    hi = np.maximum.reduceat(corners, starts, axis=0)
    vertex_group, faces, skip = _islands(mesh)
    hidden = np.zeros(len(faces), dtype=bool)
    for owner in np.unique(faces):
        if owner in skip:
            continue
        own = faces == owner
        if not 4 <= np.count_nonzero(own) <= _MAX_PLANES:
            continue
        hull = vertices[vertex_group == owner]
        a, b = hull.min(axis=0) - _EPS, hull.max(axis=0) + _EPS
        selected = ~own & ~hidden
        for i in range(3):
            selected &= (lo[:, i] >= a[i]) & (hi[:, i] <= b[i])
        targets = np.flatnonzero(selected)
        if targets.size == 0:
            continue
        planes = normals[own]
        distances = np.einsum("ij,ij->i", planes, corners[starts[own]])
        # A concave, inward or degenerate shell is not a safe occluder.
        if np.any(np.linalg.norm(planes, axis=1) < 0.99) or (hull @ planes.T - distances).max() > _EPS:
            continue
        buried = _inside(corners, normals, counts, starts, targets, planes, distances)
        hidden[targets[buried]] = True
    return hidden, int((counts[hidden] - 2).sum())


def remove_buried(obj):
    """Remove only fully occluded polygons of this rigid object. Return triangles saved."""
    mesh = obj.data
    if not mesh.polygons:
        return 0
    hidden, saved = _hidden(mesh)
    if not saved:
        return 0

    # The edge of a cut can lie on a smooth cylinder. Carry each surviving
    # corner normal through deletion, along with its UV and colour data.
    original = _array(mesh.corner_normals, "vector", 3, np.float32)
    layer = mesh.attributes.new("_source_normal", "FLOAT_VECTOR", "CORNER")
    name = layer.name
    layer.data.foreach_set("vector", original.ravel())
    bm = bmesh.new()
    try:
        bm.from_mesh(mesh)
        bmesh.ops.delete(bm, geom=[f for f in bm.faces if hidden[f.index]], context="FACES")
        bm.to_mesh(mesh)
    finally:
        bm.free()
    layer = mesh.attributes[name]
    normals = _array(layer.data, "vector", 3, np.float32)
    mesh.attributes.remove(layer)
    mesh.update()
    mesh.normals_split_custom_set(normals)
    return saved
