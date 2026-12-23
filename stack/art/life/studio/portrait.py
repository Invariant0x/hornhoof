"""Bake Blender Studio CC0 head geometry and short-range occlusion.
Run by Blender --factory-startup --disable-autoexec on the supplied source
mesh.blend. No source torso, hands or other assets are exported.
"""

import base64
import json
from math import sin, cos, sqrt
from pathlib import Path
import struct

import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree


def occlusion(pos, triangles):
    # Cosine-weighted hemisphere at every vertex, with a second low-pass
    # pass across adjacent triangles to prevent high-frequency speckling.
    points = pos[triangles]
    norms = np.cross(points[:, 1] - points[:, 0], points[:, 2] - points[:, 0])
    values = np.zeros_like(pos)
    for i in range(3):
        np.add.at(values, triangles[:, i], norms)
    values /= np.maximum(np.linalg.norm(values, axis=1), 1e-10)[:, None]
    tree = BVHTree.FromPolygons(pos.tolist(), triangles.tolist(), all_triangles=True)
    ao = np.ones(len(pos))
    for index, center in enumerate(pos):
        if center[0] < -0.025:
            continue
        n = Vector(values[index])
        t = n.orthogonal().normalized()
        b = t.cross(n)
        p = Vector(center) + n * 0.000185
        for j in range(32):
            r = sqrt((j + 0.5) / 32.0)
            a = j * 2.3999632 + index * 0.87812
            ray = n * sqrt(1 - r * r) + t * (r * cos(a)) + b * (r * sin(a))
            distance = tree.ray_cast(p, ray, 0.034)[3]
            if distance:
                ao[index] -= (1 - distance / 0.034) / 32
    cells = triangles.flatten()
    smooth = np.bincount(
        cells, weights=ao[np.roll(triangles, -1, axis=1)].flatten(), minlength=len(pos)
    ) / np.maximum(1, np.bincount(cells, minlength=len(pos)))
    return np.round(np.clip(0.71 * ao + 0.29 * smooth, 0, 1) * 255).astype("u1").tobytes()


def bake(sex):
    body = bpy.data.objects["GEO-body_" + sex + "_realistic"]
    body.hide_viewport = False
    body.modifiers["Multires"].levels = 1
    eye = bpy.data.objects[body.name + ".eye.L"].matrix_world.translation.z
    mesh = body.evaluated_get(bpy.context.evaluated_depsgraph_get()).data
    verts = np.empty(len(mesh.vertices) * 3, np.float32)
    mesh.vertices.foreach_get("co", verts)
    verts = verts.reshape((-1, 3)).astype(np.float64)
    regions = np.empty(len(mesh.polygons), np.int32)
    mesh.attributes[".sculpt_face_set"].data.foreach_get("value", regions)
    local = {}
    tags = []
    faces = []
    for i, p in enumerate(mesh.polygons):
        x, y, z = p.center
        if (
            z < eye - 0.148
            or (regions[i] in (7, 8) and y > -0.141)
            or (regions[i] in (2, 3) and y > -0.119)
        ):
            continue
        ids = []
        for index in p.vertices:
            if index not in local:
                local[index] = len(local)
                tags.append(regions[i])
            ids.append(local[index])
        for j in range(1, len(ids) - 1):
            faces.append([ids[0], ids[j], ids[j + 1]])
    x, y, z = verts[list(local)].T
    pos = np.stack((-y - 0.037, z - eye, -x), axis=1)
    triangles = np.asarray(faces, "<u2")
    print("Head, triangles and AO rays", sex, len(local), len(faces), len(pos) * 32)
    return b"".join(
        [
            struct.pack("<HH", len(local), len(faces)),
            np.round(pos * 120000).astype("<i2").tobytes(),
            np.asarray(tags, "u1").tobytes(),
            occlusion(pos, triangles),
            triangles.tobytes(),
        ]
    )


output = bake("female") + bake("male")
target = Path(__file__).resolve().parents[4] / "src/slices/directions/ship/life/ui/web" / "portraits.json"
target.write_text(json.dumps(base64.b64encode(output).decode("ascii")) + "\n")
print(target, len(output))
