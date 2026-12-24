"""Audit the two unpacked Blender GLBs before geometry compression.

Run with Blender's Python (NumPy). A graph edge alone cannot show whether a
counter, a beam or a second wall actually blocks the centre of an airlock.
"""

import json
from pathlib import Path
import struct
import sys
import numpy as np

root = Path(__file__).resolve().parents[3]
plan = json.loads((root / "src/slices/directions/ship/flight/ui/web/bridge/plan.json").read_text())


def primitives(path):
    raw = Path(path).read_bytes()
    length = struct.unpack_from("<I", raw, 12)[0]
    scene = json.loads(raw[20 : 20 + length])

    def read(i):
        a = scene["accessors"][i]
        v = scene["bufferViews"][a["bufferView"]]
        code = {5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}[a["componentType"]]
        cols = {"VEC3": 3, "VEC4": 4, "SCALAR": 1}[a["type"]]
        step = np.dtype(code).itemsize
        pos = 28 + length + v.get("byteOffset", 0) + a.get("byteOffset", 0)
        m = np.ndarray(
            (a["count"], cols),
            dtype=code,
            buffer=raw,
            offset=pos,
            strides=(v.get("byteStride", step * cols), step),
        )
        if a.get("normalized"):
            return m.astype("f") / np.iinfo(m.dtype).max
        return m

    for mesh in scene["meshes"]:
        for part in mesh["primitives"]:
            points = read(part["attributes"]["POSITION"])
            vertices = points[:, [0, 2, 1]].copy()
            vertices[:, 1] *= -1
            ids = np.round(read(part["attributes"]["COLOR_0"])[:, :2] * 255).astype("u1")
            triangles = read(part["indices"]).reshape(-1, 3)
            if not np.all(ids[triangles[:, 0]] == ids[triangles[:, 1]]) or not np.all(
                ids[triangles[:, 0]] == ids[triangles[:, 2]]
            ):
                raise AssertionError("Mixed visibility tags")
            yield vertices[triangles], ids[triangles[:, 0]]


def intersection(faces, lo, hi):
    # Polygon clipping against all six sides of a pedestrian clearance box.
    def clip(poly, k, value, sign):
        section = []
        for i, q in enumerate(poly):
            p = poly[i - 1]
            a = (q[k] - value) * sign
            b = (p[k] - value) * sign
            if b * a < 0:
                section.append(p + (q - p) * (b / (b - a)))
            if a >= 0:
                section.append(q)
        return section

    for i in faces:
        poly = tri[i]
        for k in range(3):
            poly = clip(poly, k, lo[k], 1)
            poly = clip(poly, k, hi[k], -1)
            if not len(poly):
                break
        if len(poly) > 2:
            yield i


args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
meshes = [g for path in args for g in primitives(path)]
tri = np.concatenate([g[0] for g in meshes])
tags = np.concatenate([g[1] for g in meshes])
mins = tri.min(axis=1)
maxs = tri.max(axis=1)


def mask(active, candidates):
    allowed = np.zeros(256, dtype=bool)
    allowed[list(active) + [0]] = True
    if not set(active).isdisjoint({13, 17, 24}):
        allowed[27] = True
    allowed[128:] = ~allowed[:128]
    return allowed[candidates[:, 0]] & allowed[candidates[:, 1]]


def aperture(link):
    x, y = link["start"]
    u, v = link["end"]
    horizontal = x != u or link.get("builtIn") and link["b"] in (10, 13)
    across, along = 0.364, 0.39
    lx, ly = (along, across) if horizontal else (across, along)
    return np.array([x - lx, y - ly, 0.16]), np.array([u + lx, v + ly, 1.709])


failures = 0
checks = 0
for link in [
    *plan["links"],
    dict(a=1, b=17, start=[0.884, -1.105], end=[0.884, -1.105], builtIn=True, virtual="door"),
    # The pilot cabin's cap is on its outside edge, not in the doorway
    # of the internal dogleg, which is removed with the corridor.
    dict(a=1, b=17, start=[0.354, 0.193], end=[0.354, 0.193], builtIn=True, virtual="cap"),
]:
    lo, hi = aperture(link)
    f = np.flatnonzero(np.all((maxs > lo) & (mins < hi), axis=1))
    hits = np.array(list(intersection(f, lo, hi)), dtype="i")
    a, b = link["a"], link["b"]
    for size in range(1, len(plan["order"]) + 1):
        active = set(plan["order"][:size])
        gallery = not active.isdisjoint({13, 17, 24})
        if link.get("virtual"):
            expected_open = gallery or link["virtual"] == "door"
        elif not gallery and link.get("builtIn") and b in (13, 17):
            # Without its branches the service spine is capped once at the cabin.
            continue
        elif not (a in active or b in active):
            continue
        elif a == 24 and not gallery:
            continue
        else:
            expected_open = a in active and b in active
        checks += 1
        live = hits[mask(active, tags[hits])]
        if bool(len(live)) == expected_open:
            failures += 1
            print(
                "Blocked" if expected_open else "No cap",
                size,
                a,
                b,
                link["start"],
                np.unique(tags[live], axis=0),
            )
            break
print(f"{len(tri)} triangles · {len(plan['links'])} joints · {checks} clearance checks · {failures} issues")
sys.exit(bool(failures))
