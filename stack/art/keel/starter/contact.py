"""Cycles contact shadows in an independent glTF occlusion UV set.

Only the welded shell shares an occlusion space. A door, pod or movable kit
never leaves a shadow printed on the steel surface underneath it.
"""

import os
import subprocess

import bpy
from mathutils import Vector


def unwrap(objects, size, padding=1.6):
    bpy.ops.object.select_all(action="DESELECT")
    for ob in objects:
        ob.select_set(True)
        coords = ob.data.uv_layers
        coords.active = coords.new(name="ContactUV", do_init=False)
        coords.active.active_render = True
    bpy.context.view_layer.objects.active = objects[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(
        angle_limit=1.18,
        island_margin=padding / size,
        margin_method="FRACTION",
        rotate_method="AXIS_ALIGNED_Y",
        area_weight=0.42,
        scale_to_bounds=True,
    )
    bpy.ops.object.mode_set(mode="OBJECT")


def bake_mesh(frame, objects):
    bpy.ops.object.select_all(action="DESELECT")
    for i, obj in enumerate(objects):
        copy = obj.copy()
        copy.data = obj.data.copy()
        if obj.name not in frame:
            copy.location += Vector((21.0 * (1 + i % 5), 19.0 * (i // 5), 0.0))
        bpy.context.collection.objects.link(copy)
        copy.select_set(True)
    bpy.context.view_layer.objects.active = copy
    bpy.ops.object.join()
    copy.data.materials.clear()
    return copy


def bake_target(m, image, rays):
    m.use_nodes = True
    tree = m.node_tree
    tree.nodes.clear()
    node = tree.nodes.new
    link = tree.links.new
    out = node("ShaderNodeOutputMaterial")
    em = node("ShaderNodeEmission")
    ao = node("ShaderNodeAmbientOcclusion")
    ao.samples = rays
    ao.inputs["Distance"].default_value = 0.46
    mix = node("ShaderNodeMath")
    mix.operation = "MULTIPLY_ADD"
    mix.inputs[1].default_value = 0.87
    mix.inputs[2].default_value = 0.13
    link(ao.outputs["AO"], mix.inputs[0])
    link(mix.outputs[0], em.inputs["Color"])
    link(em.outputs["Emission"], out.inputs["Surface"])
    target = node("ShaderNodeTexImage")
    target.image = image
    tree.nodes.active = target


def trace(groups, frame, out, rays, size=3072, padding=1.6, quality=97, fit_uv=False):
    scene = bpy.context.scene
    objects = [v for k, v in groups.items() if k not in {"Gauge", "Glass"}]
    unwrap(objects, size, padding)
    if fit_uv:
        from lightmap_fit import fit_lightmap

        # Keep a clear outer gutter, also when the atlas wraps at a mip level.
        # An exact 1.0 doubles the quantisation step for that meshopt stream.
        from surface import vectors
        for obj in objects:
            corners = obj.data.uv_layers["ContactUV"].uv
            uv = vectors(corners, "vector", 2)
            corners.foreach_set("vector", (uv * (1 - 4 / size) + 2 / size).ravel())
        adjusted = sum(fit_lightmap(obj.data) for obj in objects)
        print("UV corners fitted to export precision", adjusted, flush=True)
    for ob in scene.objects:
        ob.hide_render = True
    joint = bake_mesh(frame, objects)
    joint.hide_render = False
    print("Baking contact atlas", size, rays, flush=True)
    m = bpy.data.materials.new("Access")
    joint.data.materials.append(m)
    sheet = bpy.data.images.new("Contact atlas", width=size, height=size, alpha=False, float_buffer=True)
    sheet.colorspace_settings.name = "Non-Color"
    bake_target(m, sheet, rays)
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 1
    scene.cycles.max_bounces = 0
    scene.cycles.use_denoising = False
    scene.render.bake.margin_type = "EXTEND"
    result = bpy.ops.object.bake(type="EMIT", margin=max(3, round(padding)), uv_layer="ContactUV")
    if "FINISHED" not in result:
        raise RuntimeError("Contact bake was interrupted")
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = quality
    scene.render.image_settings.color_mode = "BW"
    scene.view_settings.view_transform = "Raw"
    path = out / "Contact.jpg"
    sheet.save_render(str(path), scene=scene)
    # Recode the same DCT coefficients as progressive scans, without another lossy encode.
    jpeg = os.environ.get("JPEGTRAN", "jpegtran")
    path.write_bytes(subprocess.check_output([jpeg, "-copy", "none", "-optimize", "-progressive", str(path)]))
    bpy.data.objects.remove(joint, do_unlink=True)
    bpy.data.materials.remove(m)
    bpy.data.images.remove(sheet)
    for ob in scene.objects:
        ob.hide_render = False
    for obj in objects:
        uv = obj.data.uv_layers
        uv.active = uv["Sheet"]
        uv.active.active_render = True
    return path


def bind(path, groups):
    atlas = bpy.data.images.load(str(path))
    atlas.colorspace_settings.name = "Non-Color"
    output = bpy.data.node_groups.new("glTF Material Output", "ShaderNodeTree")
    output.interface.new_socket(name="Occlusion", in_out="INPUT", socket_type="NodeSocketFloat")
    surfaces = {}
    for key, obj in groups.items():
        if key in {"Glass", "Gauge"}:
            continue
        for i, m in enumerate(obj.data.materials):
            if m["finish"] == "glass" or m.node_tree.nodes.get("Lamp"):
                continue
            if m.name not in surfaces:
                copy = m.copy()
                copy.name = m.name + "_oc"
                tree = copy.node_tree
                uv = tree.nodes.new("ShaderNodeUVMap")
                uv.uv_map = "ContactUV"
                img = tree.nodes.new("ShaderNodeTexImage")
                img.image = atlas
                node = tree.nodes.new("ShaderNodeGroup")
                node.node_tree = output
                tree.links.new(uv.outputs[0], img.inputs[0])
                tree.links.new(img.outputs[0], node.inputs[0])
                surfaces[m.name] = copy
            obj.data.materials[i] = surfaces[m.name]
