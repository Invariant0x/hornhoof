"""Studio bake for the two free Quaternius Universal Animation Libraries.
Blender runs headless with factory defaults. The source GLBs are never shipped.
Usage: blender -b -t 3 --factory-startup --disable-autoexec --python
studio/retarget.py -- <directory containing UAL1_Standard.glb and UAL2_Standard.glb>
"""

from pathlib import Path
import bpy
import json
import sys
import math
import base64
import numpy as np
from mathutils import Matrix

source = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
product = Path(__file__).resolve().parents[4] / "src/slices/directions/ship/life/ui/web"
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = 30
# Blender (+X left, -Y forward, +Z up) to deck (+X forward,+Y up,+Z right).
basis = Matrix(((0, -1, 0), (0, 0, 1), (-1, 0, 0)))
inverse = basis.transposed()
selection = [
    {
        "Walk_Loop": "walk",
        "Walk_Formal_Loop": "formal",
        "Idle_Loop": "stand",
        "Idle_Talking_Loop": "speak",
        "Sitting_Enter": "sit",
        "Sitting_Exit": "rise",
        "Sitting_Idle_Loop": "chair",
        "Sitting_Talking_Loop": "discuss",
        "Fixing_Kneeling": "fix",
        "Driving_Loop": "helm",
        "PickUp_Table": "pickup",
    },
    {
        "Consume": "drink",
        "Idle_FoldArms_Loop": "fold",
        "Farm_Watering": "water",
        "LayToIdle": "riseBed",
    },
]


def load(path):
    old = set(bpy.data.objects)
    before = set(bpy.data.actions)
    bpy.ops.import_scene.gltf(filepath=str(source / path), import_pack_images=False)
    new = set(bpy.data.objects) - old
    arm = next(o for o in new if o.type == "ARMATURE")
    arm.animation_data_clear()
    for o in new:
        if o.type == "MESH":
            bpy.data.objects.remove(o, do_unlink=True)
    arm.animation_data_create()
    return arm, {a.name: a for a in set(bpy.data.actions) - before}


def array(q):
    return [q.x, q.y, q.z, q.w]


def quantize(samples):
    return base64.b64encode(np.round(np.asarray(samples) * 32766.0).astype("<i2").tobytes()).decode()


def foundation(rig):
    keep = [b for b in rig.data.bones if "leaf" not in b.name and b.name != "root"]
    names = [b.name for b in keep]
    origins = [basis @ b.head_local for b in keep]
    parents = [
        names.index(b.parent.name) if b.parent and b.parent.name in names else -1 for b in keep
    ]
    return names, origins, parents


clips = {}
for batch, requested in enumerate(selection):
    arm, actions = load("UAL" + str(batch + 1) + "_Standard.glb")
    names, origins, parents = foundation(arm)
    rest = [arm.data.bones[name].matrix_local.inverted().to_3x3() for name in names]
    for title, key in requested.items():
        action = actions[title]
        arm.animation_data.action = action
        arm.animation_data.action_slot = action.slots[0]
        start, end = action.frame_range
        # Preserve the source timing. Curves are evaluated on the actual
        # Blender armature rather than using glTF keyframe array indices.
        seconds = (end - start) * scene.render.fps_base / scene.render.fps
        frames = max(3, math.ceil(seconds * 15))
        quats = []
        for i in range(frames + 1):
            t = start + (end - start) * i / frames
            scene.frame_set(math.floor(t), subframe=t - math.floor(t))
            bones = arm.pose.bones
            row = []
            for j, name in enumerate(names):
                rotation = (basis @ bones[name].matrix.to_3x3() @ rest[j] @ inverse).to_quaternion()
                rotation.normalize()
                if i and sum(a * b for a, b in zip(array(rotation), quats[-1][j])) < 0:
                    rotation.negate()
                row.append(array(rotation))
            quats.append(row)
        # The authored motion has one transform per bone in world bind space.
        # Applying it to a new armature uses that target's exact rest lengths.
        clips[key] = {"duration": round(seconds, 5), "frames": frames, "r": quantize(quats)}
        print("Retarget", key, seconds, frames)

for sex in ["Female", "Male"]:
    target, _ = load("Superhero_" + sex + "_FullBody.gltf")
    b, starts, par = foundation(target)
    assert set(b) == set(names), "incompatible rig"
    for i, name in enumerate(names):
        match = b.index(name)
        assert (par[match] == -1 and parents[i] == -1) or b[par[match]] == names[parents[i]]
    print("Validated target rig", sex, len(b), "channels")
out = {"names": names, "parents": parents, "clips": clips}
(product / "motions.json").write_text(json.dumps(out, separators=(",", ":")) + "\n")
print("Rig and clips written", len(names), len(clips))
