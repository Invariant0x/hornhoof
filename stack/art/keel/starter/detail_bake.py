"""Transfer the machined edges of the source to a tangent-space detail atlas for the bridge."""

from pathlib import Path

import bpy
from contact import bake_mesh
from realtime import assemblies


def reference(out: Path):
    """Persist the original surfaces before the lower-density assembly is built."""
    groups = assemblies(bpy.context.scene)
    bpy.data.libraries.write(str(out / "Source.blend"), set(groups.values()), compress=True)


def source_mesh(out, names):
    with bpy.data.libraries.load(str(out / "Source.blend"), link=False) as (src, dst):
        if any(name not in src.objects for name in names):
            raise ValueError("Missing source assembly")
        dst.objects = list(names)  # Blender replaces these names in place on context exit.
    # Match by the stable assembly ID, not Blender's numeric instance suffix.
    parts = {o["assembly"]: o for o in dst.objects}
    if set(parts) != set(names):
        raise ValueError("Source assemblies and flight mesh no longer agree")
    group = bake_mesh(set(), [parts[name] for name in names])
    for ob in parts.values():
        bpy.data.objects.remove(ob, do_unlink=True)
    return group


def bake(out, high, low, size):
    scene = bpy.context.scene
    uv = low.data.uv_layers
    uv.active = uv["ContactUV"]
    uv.active.active_render = True
    material = bpy.data.materials.new("Normal transfer")
    material.use_nodes = True
    low.data.materials.append(material)
    image = bpy.data.images.new("Machining", width=size, height=size, alpha=False)
    image.colorspace_settings.name = "Non-Color"
    target = material.node_tree.nodes.new("ShaderNodeTexImage")
    target.image = image
    material.node_tree.nodes.active = target
    for ob in (high, low):
        ob.hide_render = False
        ob.select_set(True)
    bpy.context.view_layer.objects.active = low
    print("Baking original bevels", size, flush=True)
    job = bpy.ops.object.bake(
        type="NORMAL", normal_space="TANGENT", normal_r="POS_X", normal_g="POS_Y", normal_b="POS_Z",
        use_selected_to_active=True, cage_extrusion=0.0035, max_ray_distance=0.009,
        margin_type="EXTEND", margin=4, uv_layer="ContactUV",
    )
    if "FINISHED" not in job:
        raise RuntimeError("Edge projection failed")
    path = out / "Machining.png"
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.image_settings.color_depth = "8"
    scene.view_settings.view_transform = "Raw"
    image.save_render(str(path), scene=scene)
    bpy.data.materials.remove(material)
    bpy.data.images.remove(image)
    return path


def normal_material(material, image):
    tree = material.node_tree
    bsdf = next(node for node in tree.nodes if node.type == "BSDF_PRINCIPLED")
    uv = tree.nodes.new("ShaderNodeUVMap")
    uv.uv_map = "ContactUV"
    source = tree.nodes.new("ShaderNodeTexImage")
    source.image = image
    normal = tree.nodes.new("ShaderNodeNormalMap")
    normal.uv_map = uv.uv_map
    normal.inputs["Strength"].default_value = 0.6
    tree.links.new(uv.outputs[0], source.inputs["Vector"])
    tree.links.new(source.outputs["Color"], normal.inputs["Color"])
    tree.links.new(normal.outputs["Normal"], bsdf.inputs["Normal"])


def transfer(groups, out: Path, size=2048):
    """Explode every pair independently so a lifted roof casts no relief onto furniture."""
    names = sorted(set(groups) - {"Gauge", "Glass"})
    for ob in bpy.context.scene.objects:
        ob.hide_render = True
    high = source_mesh(out, names)
    low = bake_mesh(set(), [groups[name] for name in names])
    path = bake(out, high, low, size)
    for ob in (high, low):
        bpy.data.objects.remove(ob, do_unlink=True)
    for ob in bpy.context.scene.objects:
        ob.hide_render = False
    image = bpy.data.images.load(str(path))
    image.colorspace_settings.name = "Non-Color"
    done = set()
    for name in names:
        for material in groups[name].data.materials:
            if material and material.name.endswith("_oc") and material not in done:
                normal_material(material, image)
                done.add(material)
    if not done:
        raise RuntimeError("No surfaces use the new normal atlas")
    print("Normal map bound to", len(done), "finishes", flush=True)
