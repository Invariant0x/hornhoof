"""Post-import checks for decoded hard-surface glTF assets in Blender.

The first UV set is periodic sheet stock. The second shares a single,
non-overlapping lightmap over all the rigid and moving parts.
"""

from collections import defaultdict
from itertools import batched

import numpy as np


def _triangles(mesh, layer):
    coords = np.empty((len(mesh.loops), 2), np.float32)
    layer.uv.foreach_get("vector", coords.ravel())
    return coords.reshape(-1, 3, 2).astype(np.float64)


def check_triangles(mesh, layers=2):
    """Validate the mesh and UV winding after the actual glTF round trip."""
    if len(mesh.uv_layers) != layers or len(mesh.loops) != 3 * len(mesh.polygons):
        raise ValueError(f"Unexpected GLB topology or UV set count on {mesh.name}")
    indices = np.empty(len(mesh.loops), np.int32)
    mesh.loops.foreach_get("vertex_index", indices)
    points = np.empty((len(mesh.vertices), 3), np.float32)
    mesh.vertices.foreach_get("co", points.ravel())
    tri = points[indices].reshape(-1, 3, 3).astype(np.float64)
    normals = np.cross(tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0])
    if not np.isfinite(normals).all() or not np.all(normals.any(axis=1)):
        raise ValueError(f"Collapsed triangle in {mesh.name}")

    for i, layer in enumerate(mesh.uv_layers):
        uv = _triangles(mesh, layer)
        a, b = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
        if not np.isfinite(uv).all() or not np.all(a[:, 0] * b[:, 1] > a[:, 1] * b[:, 0]):
            raise ValueError(f"Collapsed or reversed texture triangle in {mesh.name}/{layer.name}")
        if i == 1 and np.any((uv < 0) | (uv > 1)):
            raise ValueError(f"Contact UV outside the atlas in {mesh.name}")


def _candidates(uv):
    """Bin lightmap AABBs and yield each pair once, including across sections."""
    lo, hi = uv.min(axis=1), uv.max(axis=1)
    bins = defaultdict(list)
    cells = np.floor(np.hstack((lo, hi)) * 256).astype(int)
    for i, (x0, y0, x1, y1) in enumerate(cells):
        nearby = set()
        for x in range(x0, x1 + 1):
            for y in range(y0, y1 + 1):
                cell = bins[x, y]
                nearby.update(cell)
                cell.append(i)
        for j in nearby:
            if lo[i, 0] < hi[j, 0] and hi[i, 0] > lo[j, 0] and lo[i, 1] < hi[j, 1] and hi[i, 1] > lo[j, 1]:
                yield i, j


def _separated(a, b):
    """Test one set of oriented edges. A shared seam is valid.

    >>> lower = np.array([[[0, 0], [1, 0], [0, 1]]])
    >>> upper = np.array([[[1, 1], [0, 1], [1, 0]]])
    >>> _separated(lower, upper).item()
    True
    >>> _separated(lower, upper - 0.05).item()
    False
    """
    edges = np.roll(a, -1, axis=1) - a
    relative = b[:, None, :, :] - a[:, :, None, :]
    side = edges[:, :, None, 0] * relative[..., 1] - edges[:, :, None, 1] * relative[..., 0]
    return np.any(side.max(axis=2) <= 1e-13, axis=1)


def check_lightmap(meshes):
    """Check the combined ContactUV atlas after check_triangles on each mesh."""
    charts = [(_triangles(m, m.uv_layers[1]), m.name) for m in meshes if len(m.uv_layers) == 2]
    if not charts:
        raise ValueError("No contact UVs found")
    uv = np.concatenate([points for points, _ in charts])
    offsets = np.cumsum([0] + [len(points) for points, _ in charts])

    def face(i):
        j = int(np.searchsorted(offsets, i, side="right")) - 1
        return f"{charts[j][1]} triangle {i - offsets[j]}"

    for pairs in batched(_candidates(uv), 2048):
        left, right = np.asarray(pairs).T
        a, b = uv[left], uv[right]
        hits = np.flatnonzero(~(_separated(a, b) | _separated(b, a)))
        if len(hits):
            i, j = pairs[hits[0]]
            raise ValueError(f"Contact UV overlap between {face(i)} and {face(j)}")
