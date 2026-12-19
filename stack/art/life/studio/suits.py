"""Retarget the CC0 Quaternius deform rig to the ship's metre-scale bind
pose. Only a clothed flight suit and hands are baked, no source body.
Input: Universal Base Characters [Standard] glTF. See studio/README.md."""

import bpy
import sys
import json
import base64
from pathlib import Path
import numpy as np
from mathutils import Matrix

source = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
out = Path(__file__).resolve().parents[4] / "src/slices/life/ui/web"
skeleton = json.loads((out / "motions.json").read_text())
names = skeleton["names"]
basis = Matrix(((0, -1, 0), (0, 0, 1), (-1, 0, 0)))
bpy.ops.wm.read_factory_settings(use_empty=True)


def smooth(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def pack(array, kind):
    return base64.b64encode(np.asarray(array, dtype=kind).tobytes()).decode()


def adapt(sex):
    fine = sex == "Female"
    xset = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(
        filepath=str(source / ("Superhero_" + sex + "_FullBody.gltf")), import_pack_images=False
    )
    new = set(bpy.data.objects) - xset
    arm = next(o for o in new if o.type == "ARMATURE")
    obj = max([o for o in new if o.type == "MESH"], key=lambda o: len(o.data.vertices))
    mesh = obj.data
    rest = {name: np.array(basis @ arm.data.bones[name].head_local) for name in names}
    positions = np.array([basis @ v.co for v in mesh.vertices], np.float64)
    normals = np.array([basis @ v.normal for v in mesh.vertices], np.float64)
    weights = np.zeros((len(positions), len(names)))
    for vertex in mesh.vertices:
        for group in vertex.groups:
            label = obj.vertex_groups[group.group].name
            if label.endswith("_leaf_l") or label.endswith("_leaf_r"):
                label = label.replace("04_leaf", "03")
            if label == "Head" or label == "neck_01":
                label = "spine_03"
            if label not in names:
                continue
            weights[vertex.index, names.index(label)] += group.weight
    active = (
        (weights.sum(axis=1) > 0.01)
        & (positions[:, 1] < (1.507 if fine else 1.56))
        & (positions[:, 1] > 0.24)
    )
    mesh.calc_loop_triangles()
    faces = [tuple(t.vertices) for t in mesh.loop_triangles if active[list(t.vertices)].all()]
    # Smooth the base into a garment shell with tailored stretch, retaining
    # the original limb edge loops, palm anatomy and authored joint weights.
    armMask = sum(
        weights[:, i]
        for i, n in enumerate(names)
        if any(s in n for s in ("arm", "hand", "index", "middle", "pinky", "ring", "thumb"))
    )
    shoulder = rest["upperarm_l"]
    elbow = rest["lowerarm_l"]
    wrist = rest["hand_l"]
    hip = rest["thigh_l"]
    knee = rest["calf_l"]
    foot = rest["foot_l"]
    w = 0.151 if fine else 0.171
    h = 0.462 if fine else 0.464
    handSize = 0.810 if fine else 0.768
    foreLen = 0.272
    upperLen = 0.311
    hipWidth = 0.096
    side = np.sign(positions[:, 2])
    z = np.abs(positions[:, 2])
    X, Y, Z = positions.T
    mixArm = smooth(armMask, 0.0, 0.96)
    wristBlend = smooth(z, abs(wrist[2]) - 0.061, abs(wrist[2]) + 0.008)
    forearmShift = np.interp(
        z, [abs(shoulder[2]), abs(elbow[2]), abs(wrist[2])], [shoulder[0], elbow[0], wrist[0]]
    )
    upperRadius = 0.984 if fine else 0.79
    armRadius = upperRadius * (1 - wristBlend) + handSize * wristBlend
    zA = np.interp(
        z,
        [0, abs(shoulder[2]), abs(elbow[2]), abs(wrist[2]), 2],
        [
            0,
            w,
            w + upperLen,
            w + upperLen + foreLen,
            w + upperLen + foreLen + (2 - abs(wrist[2])) * handSize,
        ],
    )
    yA = (
        h
        + (Y - shoulder[1]) * armRadius
        - 0.011 * smooth(z, 0.126, 0.216) * (1 - smooth(z, 0.24, 0.40))
    )
    xA = (X - forearmShift) * armRadius
    pad = (0.0085 + 0.002 * np.sin(z * 141 + X * 36) + 0.0015 * np.cos(z * 113 + Y * 24)) * (
        1 - wristBlend
    )
    xA += normals[:, 0] * pad
    yA += normals[:, 1] * pad
    y = np.interp(
        Y,
        [0, foot[1], knee[1], hip[1], shoulder[1], 2],
        [-0.93, -0.832, -0.42, 0, h, h + (2 - shoulder[1])],
    )
    leg = 1 - smooth(y, -0.129, 0.067)
    offset = np.interp(Y, [foot[1], knee[1], hip[1]], [foot[0], knee[0], hip[0]])
    width = 0.914 if fine else 0.874
    waist = np.exp(-(((y - 0.194) / 0.099) ** 2))
    front = X - rest["pelvis"][0]
    shift = 0.009 + 0.033 * waist
    x = (front - shift) * (0.91 if fine else 0.9)
    # Drape the cloth over the ribcage, preserving volume while removing
    # body-surface relief under the fabric.
    if fine:
        chest = np.exp(-(((y - 0.351) / 0.092) ** 2)) * smooth(front, 0.047, 0.141)
        x = x * (1 - 0.714 * chest) + (0.139 - 0.039 * (z / 0.139) ** 2) * 0.714 * chest
    zB = Z * (width + 0.036 * waist)
    x = x * (1 - leg) + (X - offset) * leg
    zB = zB * (1 - leg) + (Z + side * (hipWidth - abs(hip[2]))) * leg
    # Small shell offset and seam relief along the back, seat and calves.
    coat = 0.009 + 0.007 * waist + 0.008 * np.exp(-(((y + 0.22) / 0.25) ** 2))
    crease = 0.0048 * np.sin(92 * y + 24 * z + 9 * X) * np.exp(-(((y - 0.161) / 0.062) ** 2))
    crease += 0.0051 * np.sin(86 * y + 27 * X) * np.exp(-(((y + 0.45) / 0.109) ** 2))
    x += normals[:, 0] * (coat + crease)
    zB += normals[:, 2] * (coat + crease)
    y += normals[:, 1] * 0.005
    p = np.array(
        [
            x * (1 - mixArm) + xA * mixArm,
            y * (1 - mixArm) + yA * mixArm,
            zB * (1 - mixArm) + zA * side * mixArm,
        ]
    ).T
    # Weld the artist UV splits before smooth normals and contour fitting.
    lut = {}
    indices = []
    group = []
    for i, v in enumerate(positions):
        key = tuple(np.round(v, 5))
        if key not in lut:
            lut[key] = len(group)
            group.append([])
        indices.append(lut[key])
        group[lut[key]].append(i)
    faces = np.asarray([[indices[i] for i in tri] for tri in faces])
    kept = np.unique(faces)
    faceLookup = {idx: i for i, idx in enumerate(kept)}
    faces = np.array([[faceLookup[i] for i in tri] for tri in faces])
    p = np.asarray([p[group[i]].mean(0) for i in kept])
    weights = np.asarray([weights[group[i]].mean(0) for i in kept])
    edges = np.unique(np.concatenate((faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]])), axis=0)
    take = edges[:, 0]
    other = edges[:, 1]
    coeff = np.where(np.abs(p[:, 2]) > w + 0.566, 0, 0.21)
    for _ in range(2):
        average = np.stack(
            [np.bincount(take, weights=col[other], minlength=len(p)) for col in p.T], 1
        )
        p += coeff[:, None] * (
            average / np.maximum(1, np.bincount(take, minlength=len(p)))[:, None] - p
        )
    # Clamp the shirt to a high collar, where the CC0 head joins.
    p[:, 1] = np.minimum(p[:, 1], 0.548 - 0.035 * smooth(np.abs(p[:, 2]), 0.065, 0.166))
    # Fit the cut shoulder yoke beneath the rolled collar. The male source
    # has a wider neck opening than the female source. Close the actual
    # boundary loop with weighted cloth so looking down cannot reveal space.
    directed = {(int(a), int(b)) for a, b in edges if p[a, 1] > 0.48 and p[b, 1] > 0.48}
    edge = sorted((a, b) for a, b in directed if (b, a) not in directed)
    seam = sorted({i for a, b in edge for i in (a, b)})
    assert len(edge) == len(seam) and len(seam) > 10
    reduced = np.array(seam)
    start = p[reduced].copy()
    center = np.array([0.019, 0.523, 0.0])
    end = center + (start - center) * np.array([0.41, 0, 0.43])
    central = np.zeros_like(weights[reduced])
    central[:, names.index("spine_03")] = 1
    before = {i: i for i in seam}
    for progress in [0.49, 1.0]:
        joins = []
        after = {i: len(p) + j for j, i in enumerate(seam)}
        for a, b in edge:
            joins.extend([[before[b], before[a], after[a]], [before[b], after[a], after[b]]])
        ring = start + (end - start) * progress
        if progress < 1:
            ring[:, 1] += 0.004
        p = np.concatenate((p, ring))
        faces = np.concatenate((faces, np.asarray(joins)))
        weights = np.concatenate((weights, weights[reduced] * (1 - progress) + central * progress))
        before = after
    # Cover the wrist-to-palm seam beneath detachable cuffs.
    taper = smooth(np.abs(p[:, 2]), w + 0.542, w + 0.588)
    q = np.abs(p[:, 2]) < w + 0.591
    p[q, 1] = h + (p[q, 1] - h) * (1.0 - 0.085 * taper[q])
    # Use rigged footwear supplied with Modular Character Outfits. The
    # two standards have different rest lengths, so realign the ankle and
    # inset the shaft over the matching calf instead of importing bare feet.
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(
        filepath=str(source / (sex + "_Peasant_Feet.gltf")), import_pack_images=False
    )
    shoes = max(
        [o for o in set(bpy.data.objects) - before if o.type == "MESH"],
        key=lambda o: len(o.data.vertices),
    )
    shell = shoes.data
    footPoints = np.array([basis @ v.co for v in shell.vertices], np.float64)
    bx, by, bz = footPoints.T
    bx[:] = np.interp(bx, [bx.min(), bx.max()], [-0.081, 0.197])
    by[:] = np.interp(by, [by.min(), by.max()], [-0.93, -0.565])
    for sign in [-1, 1]:
        half = bz * sign > 0
        bz[half] = (
            np.interp(
                bz[half] * sign, [(bz[half] * sign).min(), (bz[half] * sign).max()], [0.018, 0.174]
            )
            * sign
        )
    jointWeights = np.zeros((len(footPoints), len(names)))
    for v in shell.vertices:
        for g in v.groups:
            label = shoes.vertex_groups[g.group].name
            if label in names:
                jointWeights[v.index, names.index(label)] += g.weight
        if jointWeights[v.index].sum() < 0.1:
            side = "_r" if bz[v.index] > 0 else "_l"
            jointWeights[
                v.index, names.index(("calf" if by[v.index] > -0.787 else "foot") + side)
            ] = 1
    shell.calc_loop_triangles()
    shoeFaces = np.array([list(t.vertices) for t in shell.loop_triangles]) + len(p)
    faces = np.concatenate((faces, shoeFaces))
    p = np.concatenate((p, footPoints))
    weights = np.concatenate((weights, jointWeights))
    target = []
    for j, name in enumerate(names):
        point = rest[name]
        s = 1 if name.endswith("_r") else -1
        if name == "pelvis":
            v = [0, 0, 0]
        elif name.startswith("spine") or name in ("neck_01", "Head") or name.startswith("clavicle"):
            v = [0, (point[1] - hip[1]) * h / (shoulder[1] - hip[1]), point[2] * width]
        elif name.startswith("upperarm"):
            v = [0, h, s * w]
        elif name.startswith("lowerarm"):
            v = [0, h, s * (w + upperLen)]
        elif name.startswith("hand"):
            v = [0, h, s * (w + upperLen + foreLen)]
        elif name.startswith("thigh"):
            v = [0, 0, s * hipWidth]
        elif name.startswith("calf"):
            v = [0, -0.42, s * hipWidth]
        elif name.startswith("foot"):
            v = [0, -0.832, s * hipWidth]
        elif name.startswith("ball"):
            v = [0.12, -0.886, s * hipWidth]
        else:
            v = [
                (point[0] - wrist[0]) * handSize,
                h + (point[1] - wrist[1]) * handSize,
                s * (w + upperLen + foreLen + (abs(point[2]) - abs(wrist[2])) * handSize),
            ]
        target.append(v)
    joints = np.argsort(-weights, axis=1)[:, :4]
    weights = np.take_along_axis(weights, joints, 1)
    weights /= np.maximum(1e-8, weights.sum(1))[:, None]
    assert not np.any(weights.sum(1) < 0.999)
    quant = np.round(weights * 255).astype(int)
    quant[:, 0] += 255 - quant.sum(1)
    assert np.min(quant) >= 0 and np.max(quant) <= 255
    print(
        sex, len(p), len(faces), p.min(0), p.max(0), "blended", np.sum(quant[:, 0] < 255), flush=True
    )
    return {
        "p": pack(np.round(p * 31000), "<i2"),
        "j": pack(joints, "u1"),
        "w": pack(quant, "u1"),
        "t": pack(faces, "<u2"),
        "rest": np.round(target, 6).tolist(),
    }


suits = {sex: adapt(sex) for sex in ("Female", "Male")}
(out / "suits.json").write_text(json.dumps(suits, separators=(",", ":")) + "\n")
