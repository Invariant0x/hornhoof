"""Fit the CC0 Quaternius Hair_Beard to the Blender Studio jaw.
The game keeps one byte per head vertex for facial hair density."""

import base64
import json
import struct
import sys
from pathlib import Path
import bpy
import numpy as np
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

source = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
target = Path(__file__).resolve().parents[4] / "src/slices/directions/ship/life/ui/web" / "hair.json"
basis = Matrix(((0, -1, 0), (0, 0, 1), (-1, 0, 0)))
bpy.ops.wm.read_factory_settings(use_empty=True)


def sculpt():
    # Project facial hair onto the real jaw, discarding the stylised
    # source chin contour. Ignore ear triangles when selecting sideburns.
    data = base64.b64decode(json.loads((target.parent / "portraits.json").read_text()))
    count, tri = struct.unpack_from("<HH", data)
    start = 4 + 8 * count + 6 * tri
    count, tri = struct.unpack_from("<HH", data, start)
    points = np.frombuffer(data, "<i2", 3 * count, start + 4).reshape(-1, 3) / 120000
    ids = np.frombuffer(data, "u1", count, start + 4 + 6 * count)
    triangles = np.frombuffer(data, "<u2", 3 * tri, start + 4 + 8 * count).reshape(-1, 3)
    triangles = triangles[~np.isin(ids[triangles], [4, 5]).any(axis=1)]
    return points, ids, BVHTree.FromPolygons(points.tolist(), triangles.tolist(), all_triangles=True)


def fit_beard(p):
    _, _, tree = sculpt()
    for i, (x, y, z) in enumerate(p):
        # Comb the moustache upwards and bend sideburns toward the temple.
        lip = max(0, min(1, (x - 0.073) / 0.046)) * max(0, min(1, (y + 0.101) / 0.029))
        h = y + 0.0085 * lip
        if lip > 0.1:
            h += (-0.062 - h) * 0.21 * lip
        h = max(h, -0.128 + 0.038 * abs(z))
        d = Vector((x - 0.021, 0, z)).normalized()
        root = Vector((0.021, max(h, -0.115), 0))
        hit = tree.ray_cast(root + 0.201 * d, -d, 0.204)[0]
        if hit is None:
            continue
        diff = (Vector((x, h, z)) - hit).dot(d)
        layer = 0.0011 + max(-0.0039, min(0.0045, 0.32 * diff))
        if y < -0.091:
            layer += 0.00145
        if y > -0.031:
            layer -= 0.0031
        layer += 0.0021 * lip
        point = hit + d * layer
        p[i] = [point.x, h, point.z]
    return p


def bake():
    previous = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(source / "Hair_Beard.gltf"), import_pack_images=False)
    item = max(
        (o for o in set(bpy.data.objects) - previous if o.type == "MESH"),
        key=lambda o: len(o.data.vertices),
    )
    mesh = item.data
    assert len(mesh.vertices) > 400
    pts = np.array([basis @ v.co for v in mesh.vertices], np.float64)
    x, y, z = pts.T
    y -= 1.699
    x[:] = np.interp(
        x, [-0.02, 0.012, 0.03, 0.06, 0.083, 0.097], [-0.012, 0.018, 0.04, 0.084, 0.114, 0.131]
    )
    y[:] = np.interp(
        y,
        [-0.15, -0.13, -0.09, -0.08, -0.068, -0.061, -0.051, -0.01],
        [-0.133, -0.123, -0.098, -0.087, -0.072, -0.063, -0.051, -0.013],
    )
    z[:] *= 1.069
    pts = fit_beard(pts)
    mesh.calc_loop_triangles()
    faces = np.array([list(t.vertices) for t in mesh.loop_triangles])
    # Weld coincident UV boundaries for smooth silhouette normals.
    keys, inverse = np.unique(np.round(pts, 5), axis=0, return_inverse=True)
    inverse = inverse.reshape(-1)
    tris = inverse[faces]
    edges = np.unique(np.concatenate((tris[:, [0, 1]], tris[:, [1, 2]], tris[:, [2, 0]])), axis=0)
    a, b = edges.T
    for _ in range(3):
        average = np.stack(
            [np.bincount(a, weights=xyz[b], minlength=len(keys)) for xyz in keys.T], 1
        )
        keys += 0.28 * (average / np.maximum(1, np.bincount(a, minlength=len(keys)))[:, None] - keys)
    head, ids, _ = sculpt()
    stencil = BVHTree.FromPolygons(keys.tolist(), tris.tolist(), all_triangles=True)
    # Bake density into the continuous head. A second plastic shell can
    # separate from a jaw when the wearer talks or turns their head.
    coverage = []
    for index, v in enumerate(head):
        if ids[index] in (4, 5, 7, 8) or v[0] < -0.008 or v[1] > -0.007:
            coverage.append(0)
            continue
        hit = stencil.find_nearest(v, 0.022)
        if hit[0] is None:
            coverage.append(0)
        else:
            d = hit[3]
            spread = 0.009 if v[0] > 0.094 else 0.017
            coverage.append(np.exp(-((max(0, d - 0.001) / spread) ** 2) * 1.4))
    return base64.b64encode(np.round(np.array(coverage) * 255).astype("u1").tobytes()).decode(
        "ascii"
    )


target.write_text(json.dumps({"Beard": bake()}, separators=(",", ":")) + "\n")
