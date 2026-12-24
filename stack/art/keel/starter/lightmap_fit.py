"""Preserve narrow contact UV triangles across gltfpack -vt 16 -vtf."""

from collections import defaultdict

import numpy as np


_GRID = 65536
_STEPS = np.array([(i, j) for i in range(-2, 3) for j in range(-2, 3)], np.float64)


def _area(points):
    a = points[..., 1, :] - points[..., 0, :]
    b = points[..., 2, :] - points[..., 0, :]
    return a[..., 0] * b[..., 1] - a[..., 1] * b[..., 0]


def _quantize(uv):
    # The Blender exporter flips V in single precision before meshopt rounds.
    grid = uv.copy()
    grid[:, 1] = 1 - grid[:, 1]
    grid = np.floor(grid * _GRID + 0.5)
    grid[:, 1] = _GRID - grid[:, 1]
    return grid.astype(np.float64)


def _try_corner(i, rows, source, packed):
    # A candidate has to preserve all incident triangles on both the bake
    # and render lattices. Leave exact chart limits in place.
    if np.any((source[i] == 0) | (source[i] == _GRID)):
        return None
    candidates = packed[i] + _STEPS
    valid = ((candidates > 0) & (candidates < _GRID)).all(axis=1)
    neighbors = np.asarray(rows)
    for coords in (packed, source):
        a, b = coords[neighbors[:, 0]], coords[neighbors[:, 1]]
        u = b - a
        v = candidates[:, None] - a
        valid &= np.all(u[:, 0] * v[..., 1] > u[:, 1] * v[..., 0], axis=1)
    if not np.any(valid):
        return None
    choices = candidates[valid]
    cost = np.sum((choices - source[i]) ** 2, axis=1)
    best = cost.argmin()
    return (cost[best], i, choices[best]) if cost[best] <= 4 else None


def fit_lightmap(mesh):
    """Fit ContactUV after unwrapping and before baking in object mode.

    Only a corner on an otherwise collapsing triangle can move. Two grid
    units are less than 0.094 texel at 3072, within the island padding.
    Return the number of moved UV points, or fail before changing this mesh.
    """
    layer = mesh.uv_layers["ContactUV"].uv
    uv = np.empty((len(layer), 2), np.float32)
    layer.foreach_get("vector", uv.ravel())
    mesh.calc_loop_triangles()
    triangles = np.empty((len(mesh.loop_triangles), 3), np.int32)
    mesh.loop_triangles.foreach_get("loops", triangles.ravel())
    if not np.isfinite(uv).all() or np.any(_area(uv[triangles].astype(np.float64)) <= 0):
        raise ValueError(f"Invalid source ContactUV on {mesh.name}")
    packed = _quantize(uv)
    bad = np.flatnonzero(_area(packed[triangles]) <= 0)
    if not len(bad):
        return 0

    # Every loop at the same UV corner must follow it. A separate seam at
    # the same 3D vertex uses a different UV and is never pulled along.
    _, first, inverse = np.unique(uv.view(np.uint64).ravel(), return_index=True, return_inverse=True)
    tri = inverse[triangles]
    packed = packed[first]
    source = uv[first].astype(np.float64) * _GRID
    affected = np.zeros(len(source), dtype=bool)
    affected[tri[bad]] = True
    neighbors = defaultdict(list)
    for face, corner in zip(*np.nonzero(affected[tri])):
        a, b, c = np.roll(tri[face], -corner)
        neighbors[a].append((b, c))

    moved = 0
    for ids in tri[bad]:
        if _area(packed[ids]) > 0:
            continue
        options = [_try_corner(i, neighbors[i], source, packed) for i in ids]
        choice = min((p for p in options if p is not None), default=None)
        if choice is not None:
            _, i, point = choice
            source[i] = packed[i] = point
            moved += 1
    if np.any(_area(packed[tri]) <= 0):
        raise ValueError(f"Contact triangles too small for 16-bit export on {mesh.name}")
    layer.foreach_set("vector", (source[inverse] / _GRID).astype(np.float32).ravel())
    return moved
