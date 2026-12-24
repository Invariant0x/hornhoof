"""Relief, occlusion and roughness of riveted pressure panels, at 1 mm per pixel.

This sheet augments the Cycles lighting atlas. The five rectangles match the
individual plate proportions used in the hull. All distances here are in mm.
"""

from pathlib import Path
import numpy as np


TILES = (
    (0, 0, 1024, 1024),
    (1024, 0, 1024, 1024),
    (0, 1024, 2048, 512),
    (0, 1536, 2048, 320),
    (0, 1856, 2048, 192),
)
SIZE = 2048
INSET = 9


def smooth(x):
    t = np.clip(x, 0, 1)
    return t * t * (3 - 2 * t)


def tile(width, height, family):
    rng = np.random.default_rng(1107 + family)
    u = np.arange(width, dtype="f")[None, :] + 0.5
    v = np.arange(height, dtype="f")[:, None] + 0.5
    x, y = abs(u - width * 0.5), abs(v - height * 0.5)
    field = np.zeros((height, width), "f")
    finish = np.full_like(field, 0.625)
    shade = np.ones_like(field)

    def border(distance, level, rough, tone=1, radius=1.2):
        blend = smooth(0.5 - distance / (2 * radius))
        field[:] += (level - field) * blend
        finish[:] += (rough - finish) * blend
        shade[:] += (tone - shade) * blend

    def bevel(dx, dy, corner):
        return np.maximum(np.maximum(dx, dy), (dx + dy + corner) * 0.7071)

    # Continuous perimeter gasket with a raised, polished clamping lip.
    radius = 10 if family >= 3 else 22
    edge = bevel(x - width * 0.5 + 25, y - height * 0.5 + 25, radius)
    border(edge - 7, -2.5, 0.78, 0.36, 1.8)
    border(edge + 0.5, 1.5, 0.33, 0.84, 2.1)
    border(edge + 6, 0, 0.56, 1, 1.9)

    # Paired beads of a weld along one edge. The ripple spacing is physical
    # so a long seam does not grow huge scallops when viewed up close.
    t = v - height + 41
    waviness = 0.38 * np.sin(0.043 * u) + 0.21 * np.sin(0.171 * u)
    bead = (1 - smooth((abs(t + waviness) - 1.35) / 2.85)) * (1 - smooth((x - width * 0.5 + 96) / 18))
    field += bead * (1.05 + 0.39 * np.sin(0.97 * u + 0.161 * t * t))
    finish -= 0.26 * bead
    shade -= 0.126 * bead

    # Fitted bolts with a turned washer, hex socket and bright witness edge.
    def fastener(cx, cy, radius=16):
        left, right = int(cx - 28), int(cx + 28)
        top, bottom = int(cy - 28), int(cy + 28)
        q = np.s_[top:bottom, left:right]
        a = u[:, left:right] - cx
        b = v[top:bottom, :] - cy
        angle = rng.uniform(-0.5, 0.5)
        ra = a * np.cos(angle) - b * np.sin(angle)
        rb = a * np.sin(angle) + b * np.cos(angle)
        radial = np.hypot(a, b)
        hexagon = np.maximum(abs(ra), 0.5 * abs(ra) + 0.866 * abs(rb))
        for dist, level, rough, tone in (
            (radial - radius * 1.31, -1.7, 0.81, 0.35),
            (radial - radius * 1.13, 0.82, 0.29, 0.97),
            (radial - radius * 0.87, -0.6, 0.7, 0.54),
            (hexagon - radius * 0.68, 3.9, 0.33, 0.91),
            (hexagon - radius * 0.31, -0.42, 0.74, 0.24),
        ):
            blend = smooth(0.5 - dist * 0.45)
            for layer, target in ((field, level), (finish, rough), (shade, tone)):
                layer[q] += (target - layer[q]) * blend

    for margin in (69, height - 69):
        for side in (67, width - 67):
            fastener(side, margin, 13 if family > 2 else 16)
        if family == 2:
            for side in (581, 1445):
                fastener(side, margin, 11)

    if family == 0:
        # A folded inspection cover with countersunk catches.
        dx, dy = abs(u - 486), abs(v - 518)
        inset = bevel(dx - 364, dy - 374, 76)
        border(inset, -3.4, 0.78, 0.43, 2.5)
        border(inset + 9, 2.6, 0.32, 0.97, 3)
        border(inset + 18, 3.3, 0.58, 0.96, 3)
        for pivot in (306, 712):
            slot = bevel(abs(u - 845) - 34, abs(v - pivot) - 77, 14)
            border(slot - 4, -2, 0.71, 0.58)
            border(slot + 1, 3.9, 0.39, 0.9)
            border(slot + 8, 5.5, 0.46)
            border(np.maximum(abs(u - 847) - 15, abs(v - pivot) - 6), -0.6, 0.74, 0.4)
        for pivot in (206, 823):
            fastener(217, pivot)
    elif family == 1:
        # Drain grooves, locator and recessed twist lock on a plain plate.
        for k in range(3):
            d = bevel(abs(u - 744) - 134 + 18 * k, abs(v - 778 - 26 * k) - 6, 5)
            border(d, -1.87, 0.77, 0.48)
        lock = np.hypot(u - 182, v - 185)
        border(lock - 48, -1.6, 0.7, 0.46, 2.6)
        border(lock - 41, 1.4, 0.36, 0.88, 2.5)
        border(lock - 33, -0.66, 0.52, 0.8)
        border(np.maximum(abs(u - 182) - 19, abs(v - 185) - 6), -2.7, 0.73, 0.32)
    elif family == 2:
        seam = abs(u - 1238)
        border(np.maximum(seam - 4, edge + 6), -2.3, 0.67, 0.42)
        for py in (116, 396):
            for dx in (-31, 31):
                fastener(1238 + dx, py, 12)
        inset = bevel(abs(u - 302) - 103, abs(v - 238) - 52, 18)
        border(inset, -2.6, 0.7, 0.48)
        border(inset + 8, 0.9, 0.34)
        border(np.maximum(abs(u - 302) - 73, abs(v - 238) - 21), -2.8, 0.69, 0.58)
    else:
        for pos in (557, 1489):
            fastener(pos, height * 0.5, 12)

    # Compact, rolled abrasions. Height displacement, exposed metal and
    # roughness agree; the shader never scatters opaque white flecks.
    for _ in range(width * height // 12400):
        cx, cy = rng.integers([36, 36], [width - 36, height - 36])
        theta = rng.normal(0, 0.42) + rng.choice([0, 0, np.pi / 2])
        reach = min(rng.exponential(29) + 9, 129)
        r = int(reach) + 7
        x0, x1 = max(12, cx - r), min(width - 12, cx + r)
        y0, y1 = max(12, cy - r), min(height - 12, cy + r)
        q = np.s_[y0:y1, x0:x1]
        a, b = u[:, x0:x1] - cx, v[y0:y1, :] - cy
        t = (a * np.cos(theta) + b * np.sin(theta)) / reach
        along = b * np.cos(theta) - a * np.sin(theta) + t * t * rng.normal()
        pressure = (1 - smooth(abs(t))) * (1 - smooth(abs(along) / 1.24))
        field[q] -= pressure * 0.51
        finish[q] -= pressure * 0.32
    # Bake contact darkening at millimetre and centimetre scales. Leave a
    # border on each island so bilinear sampling cannot pick up a neighbour.
    for r, weight in ((2, 0.078), (6, 0.04), (17, 0.022)):
        for axis in (0, 1):
            for d in (r, -r):
                shade -= np.maximum(0, np.roll(field, d, axis) - field) * (weight / r)
    dy, dx = np.gradient(field)
    # Long rolling lines in the mill finish. Changes in the chemical wash
    # alter roughness more than luminance, keeping the plate free of specks.
    def coating(nx, ny):
        samples = rng.standard_normal((ny + 1, nx + 1), dtype=np.float32)
        t = u * (nx / width)
        s = v * (ny / height)
        i, j = t.astype(np.int32), s.astype(np.int32)
        s, t = smooth(s - j), smooth(t - i)
        lo = samples[j, i] * (1 - t) + samples[j, i + 1] * t
        hi = samples[j + 1, i] * (1 - t) + samples[j + 1, i + 1] * t
        return lo * (1 - s) + hi * s

    pools = coating(23, 11) + 0.52 * coating(76, 62)
    lines = coating(7, int(height * 0.66))
    wear = coating(136, 128)
    finish += 0.077 * pools + 0.042 * lines + 0.031 * wear
    shade *= np.clip(0.914 + 0.031 * pools + 0.031 * lines + 0.024 * wear, 0.72, 1)
    dx += 0.017 * wear
    dy += 0.052 * lines + 0.028 * wear
    inv = 0.5 / np.sqrt(dx * dx + dy * dy + 1)
    result = np.stack((0.5 - dx * inv, 0.5 - dy * inv, shade, finish), -1)
    return np.rint(np.clip(result, 0, 1) * 255).astype(np.uint8)


def produce():
    result = np.zeros((SIZE, SIZE, 4), dtype=np.uint8)
    for i, (x, y, w, h) in enumerate(TILES):
        result[y : y + h, x : x + w] = tile(w, h, i)
    return result


def plate_uv(obj, source, plan, finishes):
    """Keep lighting UVs and scatter the relief only on real armour faces.

    UV1.x packs a finish ID and a normalized coordinate on the sheet. UV1.y
    zero after glTF conversion means smooth hardware with no embossed detail.
    The material ID, plate orientation and wear travel with each mesh.
    """
    mesh = obj.data
    if not mesh.uv_layers or obj.name == "Refit":
        return
    faces = mesh.polygons
    indices = np.fromiter((face[0] for face in source.faces), np.int32)
    tags = np.asarray(source.tags, dtype=np.uint8)[indices]
    sections = tags[:, 2] // 16
    material = np.fromiter((finishes.get(m, 0) for m in source.ids), np.uint8)
    centres = np.empty((len(faces), 3), dtype=np.float32)
    normals = np.empty_like(centres)
    faces.foreach_get("center", centres.ravel())
    faces.foreach_get("normal", normals.ravel())
    centre = np.zeros((28, 2), dtype=np.float32)
    half = np.full_like(centre, 0.75)
    for r in plan["rooms"]:
        centre[r["id"]] = [r["x"], r["y"]]
        half[r["id"]] = [r["w"] * 0.5, r["d"] * 0.5]
    owner = tags[:, 0]
    rel = centres[:, :2] - centre[owner]
    near_side = ((np.abs(rel) - half[owner]) > -0.07).any(axis=1)
    a = (sections.astype(np.float32) - 1) * (np.pi / 4)
    outward = normals[:, 0] * np.cos(a) + normals[:, 1] * np.sin(a)
    high = (sections > 0) & (sections < 15) & (
        (outward > 0.4) | ((centres[:, 2] > 2.21) & (normals[:, 2] > 0.4))
    )
    low = (sections == 0) & (
        (centres[:, 2] < -0.10) | (near_side & ((rel * normals[:, :2]).sum(axis=1) > -0.01))
    )
    exterior = (low | high | (sections == 15)) & (tags[:, 3] == 255)
    material[~exterior] = 0
    if not material.any():
        return
    coords = np.empty((len(mesh.loops), 2), dtype=np.float32)
    coords[:, 0] = np.repeat((material + 0.5) / 8.0, [len(f) for f in source.faces])
    coords[:, 1] = 1.0
    area = np.empty(len(faces), dtype=np.float32)
    faces.foreach_get("area", area)
    # Curved fittings, small bolts and glass have a finish only. Explicit
    # plate islands prevent a projected hatch from crossing an existing edge.
    for i in np.flatnonzero((material > 0) & (material < 6) & (area > 0.021)):
        face = faces[int(i)]
        if not 4 <= len(face.vertices) <= 8:
            continue
        vertices = [mesh.vertices[j].co for j in face.vertices]
        edges = [p - vertices[j - 1] for j, p in enumerate(vertices)]
        axis = max(edges, key=lambda e: e.length_squared).normalized()
        lateral = face.normal.cross(axis)
        u = np.array([p.dot(axis) for p in vertices])
        v = np.array([p.dot(lateral) for p in vertices])
        width, height = np.ptp(u), np.ptp(v)
        if width < height:
            width, height = height, width
            u, v = v, -u
        if height < 0.118 or width < 0.401 or area[i] < width * height * 0.899:
            continue
        aspect = width / height
        if aspect < 2.05:
            variant = 0 if sections[i] == 15 and width > 0.77 and height > 0.56 else 1
        elif aspect < 4.95:
            variant = 2
        elif aspect < 8.8:
            variant = 3
        else:
            variant = 4
        x, y, w, h = TILES[variant]
        s = slice(face.loop_start, face.loop_start + face.loop_total)
        coords[s, 0] = (material[i] + (x + INSET + (u - u.min()) * (w - 2 * INSET) / width) / SIZE) / 8.0
        coords[s, 1] = 1.0 - (y + INSET + (v - v.min()) * (h - 2 * INSET) / height) / SIZE
    uv = mesh.uv_layers.new(name="PressurePlate", do_init=False)
    uv.data.foreach_set("uv", coords.ravel())
    mesh.uv_layers.active_index = 0
    mesh.uv_layers[0].active_render = True
    mesh.update()


if __name__ == "__main__" and "groups" not in globals():
    import sys

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from patina import png

    dst = Path(__file__).resolve().parents[3] / "src/slices/directions/ship/flight/ui/web/assets/models/plates.png"
    dst.write_bytes(png(produce()))
    print("Baked", dst.name, dst.stat().st_size, "bytes")
