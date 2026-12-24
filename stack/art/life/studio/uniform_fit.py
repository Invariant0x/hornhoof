"""Metre-scale tailoring and deformation guides for the two flight suits."""

import base64
import numpy as np


def smooth(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def pack(array, kind):
    return base64.b64encode(np.asarray(array, dtype=kind).tobytes()).decode()


def tailor(points, faces, joints, weights, fine, names):
    """Fit both trouser legs in bind space, excluding the separate boot meshes."""
    x, y, z = points.T
    # The stock inner thighs cross the centre plane by up to 23 mm. Find the
    # inseam by the joint that carries each vertex, not by its current side.
    left, right = names.index("thigh_l"), names.index("thigh_r")
    influence = ((joints == right).astype(float) - (joints == left)) * weights
    leg = np.clip(influence.sum(axis=1) / 128, -1, 1)
    leg += (np.sign(z) - leg) * smooth(-y, 0.27, 0.36)
    # Ease over the hip, straight thigh and bent knee. Blend back into the
    # centre of each boot so the calf cannot poke out through its rear seam.
    levels = [-0.64, -0.59, -0.54, -0.42, -0.30, -0.20, -0.11, -0.06, 0, 0.08, 0.16, 0.29]
    lateral = np.interp(y, levels, [0.49, 0.76, 0.83, 0.84, 0.79, 0.73, 0.74, 0.85, 0.96, 0.96, 1, 1])
    divide = smooth(-y, 0.025, 0.104)
    centre = 0.096 * leg * divide
    z[:] = centre + (z - centre) * lateral
    # Keep some width above the hip of the straighter-cut men's jacket.
    if not fine:
        z *= 1 + 0.075 * np.exp(-(((y + 0.016) / 0.092) ** 2))
    # Tuck the inseam slightly higher than the inner knee without a pinch.
    inner = smooth(-y, 0.079, 0.148) * (1 - smooth(-y, 0.23, 0.35))
    z -= 0.004 * leg * inner * (1 - smooth(abs(z), 0.02, 0.08))
    # Preserve the centre seam itself where both thighs have equal weight.
    # Over the first 35 mm on either side, ease out of the hip joint blend.
    gusset = smooth(-y, 0.045, 0.066) * (1 - smooth(-y, 0.081, 0.131))
    z += (0.006 * leg - z) * gusset * (1 - smooth(abs(z), 0.009, 0.035))
    # Shift the trouser volume back over the ankle. The front drapes down
    # from the abdomen, the back bridges the seat and relaxes into the thigh.
    if fine:
        depth = [0.47, 0.77, 0.82, 0.88, 0.84, 0.78, 0.81, 0.86, 0.91, 0.94, 1.025, 1]
        shift = [19, 31, 28, 9, 1, -9, -17, -11, -2, 0, -1, 0]
    else:
        depth = [0.49, 0.76, 0.82, 0.83, 0.79, 0.77, 0.83, 0.89, 0.92, 0.94, 1, 1]
        shift = [14, 19, 17, 6, 4, 1, -5, -7, -4, -2, 0, 0]
    x[:] = x * np.interp(y, levels, depth) + np.interp(y, levels, shift) * 0.001
    # Relax muscle relief and sharp folds while preserving the crotch and
    # the volume of the two panels. Each pass uses the original edge loops.
    back = 1 - smooth(x, -0.08, -0.025)
    seat = np.exp(-(((y + 0.028) / 0.088) ** 2))
    x -= 0.007 * seat * back * np.exp(-((z / 0.035) ** 2))
    take, other = faces.ravel(), np.roll(faces, -1, axis=1).ravel()
    count = np.bincount(take, minlength=len(points))
    relax = smooth(y, -0.414, -0.159) * (1 - smooth(y, 0.098, 0.266))
    for _ in range(3):
        average = np.column_stack([np.bincount(take, v[other]) for v in points.T])
        points += 0.28 * relax[:, None] * (average / count[:, None] - points)
    for joint, sign in [(left, -1), (right, 1)]:
        panel = (joints[:, 0] == joint) & (y < -0.05) & (y > -0.26)
        assert panel.any() and np.min(sign * z[panel]) > 0.002, "crossed trouser panels"


def stiffen_soles(points, joints, weights, names):
    """The boot shaft follows the shin, the heel rolls with the foot."""
    for side in ("_l", "_r"):
        calf = names.index("calf" + side)
        foot = names.index("foot" + side)
        rows, source = np.where((joints == calf) & (weights > 0) & (points[:, 1:2] < -0.86))
        dest = np.argmax(joints[rows] == foot, axis=1)
        assert np.all(joints[rows, dest] == foot)
        share = smooth(-points[rows, 1], 0.86, 0.903)
        transfer = np.round(weights[rows, source] * share).astype(int)
        weights[rows, source] -= transfer
        weights[rows, dest] += transfer
        assert np.all(weights[rows].sum(axis=1) == 255)


def trim_boot(points, faces, joints, weights):
    """Remove the separate rolled cuffs and tuck the shaft into the calf."""
    # The footwear includes a shaft, outsole, straps and two disconnected
    # folded bands per boot. Retain components extending below those bands.
    parent = np.arange(len(points))

    def root(index):
        while parent[index] != index:
            index = parent[index]
        return index

    for a, b, c in faces:
        parent[root(a)] = parent[root(b)] = root(c)
    groups = np.array([root(i) for i in range(len(points))])
    keep = np.isin(groups, groups[points[:, 1] < -0.662])
    remap = np.cumsum(keep) - 1
    faces = remap[faces[keep[faces[:, 0]]]]
    cuff = points[keep]
    x, y, z = cuff.T
    # The top edge lies entirely inside the trouser leg. The two surfaces
    # cross below that hidden lip and follow the same shin during flexion.
    upper = smooth(y, -0.703, -0.596)
    x[:] = x * (1 - 0.29 * upper) - 0.008 * upper
    centre = np.sign(z) * 0.099
    z[:] = centre + (z - centre) * (1 - 0.29 * upper)
    return cuff, faces, joints[keep], weights[keep]


def sleeve_controls(points, joints, weights, rest, fine, names):
    """Bend the sleeve around an intermediate elbow, twist below the joint."""
    extra = []
    for side, sign in (("_l", -1), ("_r", 1)):
        upper = names.index("upperarm" + side)
        fore = names.index("lowerarm" + side)
        centre = np.array(rest[fore])
        bend, twist = len(names) + len(extra), len(names) + len(extra) + 1
        extra.extend(["bend" + side, "twist" + side])
        rest.extend([rest[fore], rest[fore]])
        depth = points[:, 2] * sign - abs(centre[2])
        mask = (points[:, 1] > 0.31) & (depth > -0.155) & (depth < 0.222)
        d = depth[mask]
        # Round away strong anatomical relief under the work sleeve. Leave
        # the upper armhole, skin and cuff transition in their original fit.
        delta = points[mask, :2] - centre[:2]
        radius = np.linalg.norm(delta, axis=1)
        shell = np.interp(d, [-0.12, -0.06, 0, 0.064, 0.15], [0.054, 0.051, 0.049, 0.05, 0.043])
        shell *= 1 if fine else 1.1
        fit = smooth(d, -0.155, -0.079) * (1 - smooth(d, 0.105, 0.2))
        delta *= (1 + 0.75 * fit * (shell / radius - 1))[:, None]
        points[mask, :2] = centre[:2] + delta
        # The guide rotates half as far as the forearm. It retains the
        # elbow's radius even where linear blending would collapse it.
        mid = smooth(d, -0.083, -0.005)
        lower = smooth(d, 0.005, 0.082)
        wrist = smooth(d, 0.075, 0.201)
        mix = np.column_stack((1 - mid, mid - lower, lower - wrist, wrist))
        mix = np.clip(mix, 0, 1)
        mix /= mix.sum(axis=1)[:, None]
        quant = np.round(mix * 255).astype(int)
        quant[np.arange(len(d)), np.argmax(quant, axis=1)] += 255 - quant.sum(axis=1)
        order = np.argsort(-quant, axis=1)
        joints[mask] = np.array([upper, bend, fore, twist])[order]
        weights[mask] = np.take_along_axis(quant, order, 1)
    if fine:
        # Ease the sleeve into the articulated cuff. Keep the hand,
        # shoulder opening and segment lengths unchanged.
        shoulder = rest[names.index("upperarm_r")]
        elbow = rest[names.index("lowerarm_r")][2]
        wrist = rest[names.index("hand_r")][2]
        z = np.abs(points[:, 2])
        sleeve = smooth(z, shoulder[2], shoulder[2] + 0.105)
        sleeve *= 1 - smooth(z, wrist - 0.115, wrist - 0.037)
        sleeve[points[:, 1] < 0.33] = 0
        taper = 1 - sleeve * (0.036 + 0.161 * smooth(z, elbow - 0.128, elbow + 0.021))
        points[:, 0] *= taper
        points[:, 1] = shoulder[1] + (points[:, 1] - shoulder[1]) * taper
    return extra


def finish_uniform(p, faces, joints, quant, target, n, fine, names):
    # All corrections share the same quantised bind mesh. Retain the clip's
    # original joint order, appending deformation guides only to the suit.
    p = np.round(p * 31000) / 31000
    cloth_faces = faces[faces[:, 0] < n]
    tailor(p[:n], cloth_faces, joints[:n], quant[:n], fine, names)
    stiffen_soles(p[n:], joints[n:], quant[n:], names)
    target = list(target)
    extra = sleeve_controls(p[:n], joints[:n], quant[:n], target, fine, names)
    boots, tris, ids, weights = trim_boot(p[n:], faces[faces[:, 0] >= n] - n, joints[n:], quant[n:])
    assert np.all(quant.sum(axis=1) == 255) and np.all(quant >= 0)
    assert np.max(joints) < len(target) and len(target) == len(names) + len(extra)
    assert np.all(np.isfinite(p)) and np.all(np.isfinite(boots))
    return {
        "p": pack(np.round(np.vstack((p[:n], boots)) * 31000), "<i2"),
        "j": pack(np.vstack((joints[:n], ids)), "u1"),
        "w": pack(np.vstack((quant[:n], weights)), "u1"),
        "t": pack(np.vstack((cloth_faces, tris + n)), "<u2"),
        "rest": np.round(target, 6).tolist(),
        "guides": extra,
    }
