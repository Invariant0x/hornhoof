"""Aged pressure shell and polished edge stock for the orbital terminal.

Sheet UVs are in metres. Every berth shares the same three small material
maps and a single, independent atlas of contact shadows on the second UV set.
"""

from math import sin

import bpy
import numpy as np

from contact import bind, trace
from realtime import assemblies, camera_independent, prepare_tangents
from surface import MODELS
from terminal_parts import LUMINAIRE, POLISHED, STOCK


def tile(name, rgb, linear=True):
    h, w, _ = rgb.shape
    image = bpy.data.images.new(name, width=w, height=h, alpha=False)
    image.colorspace_settings.name = "Non-Color" if linear else "sRGB"
    rgba = np.ones((h, w, 4), dtype=np.float32)
    rgba[:, :, :3] = rgb
    image.pixels.foreach_set(rgba.ravel())
    image.pack()
    return image


def mottling(size, rng, nx, ny):
    """Tileable irregular wear; the elongated fields follow the rolled sheet."""
    grid = rng.standard_normal((ny, nx), dtype=np.float32)

    def stretch(values, n, axis):
        p = np.arange(size, dtype=np.float32) * (n / size)
        i = p.astype(np.int32)
        t = p - i
        weight = (t * t * (3 - 2 * t)).astype(np.float32)
        if axis == 0:
            weight = weight[:, None]
        return np.take(values, i, axis=axis) * (1 - weight) + np.take(values, (i + 1) % n, axis=axis) * weight

    return stretch(stretch(grid, nx, 1), ny, 0)


def mill_stock():
    """Separate brushed grain from broad patches of worn passivation."""
    src = bpy.data.images.load(str(MODELS / "patina.png"), check_existing=True)
    src.colorspace_settings.name = "Non-Color"
    src.alpha_mode = "CHANNEL_PACKED"
    w, h = src.size
    data = np.empty(len(src.pixels), dtype=np.float32)
    src.pixels.foreach_get(data)
    pixels = data.reshape(h // 2, 2, w // 2, 2, 4).mean(axis=(1, 3))
    x, y, grain, wear = pixels.transpose(2, 0, 1)
    # Blend in a coarser, seamless layer of mottling to break up the rolling
    # direction of long beams. The patina source is already periodic.
    oxide = sum(np.roll(wear, (offset, -offset), (0, 1)) for offset in (-12, -7, 0, 7, 12)) / 5
    rng = np.random.default_rng(2416)
    scale = w // 2
    handling = mottling(scale, rng, 12, 16)
    etch = mottling(scale, rng, 67, 43)
    grind = mottling(scale, rng, 134, 11)
    pits = np.clip((etch + 0.55 * handling - 1.08) * 1.18, 0, 1)
    scars = (wear - 0.50) * 1.7 + (oxide - 0.50) * 2.66 + 0.113 * handling + 0.071 * etch + 0.047 * grind
    patina = np.clip(0.763 + scars - 0.413 * pits, 0.163, 1.0)
    colour = np.stack((patina * 0.968 + 0.046 * pits, patina * 0.988, patina - 0.071 * pits), axis=-1)
    # High points are more polished. A diffuse recess keeps a rough oxide skin.
    rough = np.clip(0.753 + 3.3 * (grain - 0.584) - 0.81 * scars + 0.13 * pits, 0.31, 1.0)
    metal = np.clip(0.92 + 0.61 * scars, 0.65, 1.0)
    stock = np.stack((np.ones_like(metal), rough, metal), axis=-1)
    dx, dy = 3.43 * (x - 0.5), 3.43 * (y - 0.5)
    dx += 0.085 * (np.roll(pits, 1, axis=1) - pits)
    dy += 0.085 * (np.roll(pits, 1, axis=0) - pits)
    dz = np.sqrt(np.maximum(0, 1 - dx * dx - dy * dy))
    normal = 0.5 + 0.5 * np.stack((dx, dy, dz), axis=-1)
    return (tile("Milled stock", colour, False), tile("Tool marks", normal), tile("Passivation", stock))


def plate_material(name, images, metallic, roughness):
    m = bpy.data.materials.new(name)
    m["finish"] = "metal"
    m.use_nodes = True
    nodes = m.node_tree.nodes
    link = m.node_tree.links.new
    base = nodes.get("Principled BSDF")

    def sampler(image):
        node = nodes.new("ShaderNodeTexImage")
        node.image = image
        return node.outputs["Color"]

    colours = nodes.new("ShaderNodeVertexColor")
    colours.layer_name = "Alloy"
    pigment = nodes.new("ShaderNodeMixRGB")
    pigment.blend_type = "MULTIPLY"
    pigment.inputs[0].default_value = 1
    link(sampler(images[0]), pigment.inputs[1])
    link(colours.outputs["Color"], pigment.inputs[2])
    link(pigment.outputs[0], base.inputs["Base Color"])

    normal = nodes.new("ShaderNodeNormalMap")
    normal.inputs["Strength"].default_value = 0.82
    link(sampler(images[1]), normal.inputs["Color"])
    link(normal.outputs[0], base.inputs["Normal"])
    channels = nodes.new("ShaderNodeSeparateColor")
    link(sampler(images[2]), channels.inputs["Color"])
    for channel, key, strength in ((1, "Roughness", roughness), (2, "Metallic", metallic)):
        gain = nodes.new("ShaderNodeMath")
        gain.operation = "MULTIPLY"
        gain.inputs[1].default_value = strength
        link(channels.outputs[channel], gain.inputs[0])
        link(gain.outputs[0], base.inputs[key])
    return m


def plate_colours(kit, mesh, skins):
    """Assign the two pieces of stock without splitting each colour into its own draw."""
    rgba = np.ones((len(mesh.loops), 4), dtype=np.float32)
    materials = list(skins)
    slots, finishes = [], []
    for original in mesh.materials:
        name = original.name
        if name in STOCK:
            slots.append(int(name in POLISHED))
            finishes.append(kit.palette.defs[name][0])
        else:
            assert name in LUMINAIRE or name == "portGlass"
            slots.append(len(materials))
            materials.append(original)
            finishes.append(None)

    indices = []
    for f in mesh.polygons:
        indices.append(slots[f.material_index])
        colour = finishes[f.material_index]
        if colour is None:
            continue
        x, y, z = f.center
        exposed = abs(f.normal.z) < 0.94 and f.area < 0.021
        # Manufacturing lots differ slightly. Rubbed edges expose pale metal.
        alloy = np.asarray(colour) * (1.03 + 0.104 * sin(3.87 * x + 8.31 * y + 4.71 * z))
        if exposed:
            alloy = alloy * 1.18 + (0.008, 0.009, 0.009)
        rgba[f.loop_start : f.loop_start + f.loop_total, :3] = alloy
    mesh.materials.clear()
    for material in materials:
        mesh.materials.append(material)
    mesh.polygons.foreach_set("material_index", indices)
    attr = mesh.color_attributes.new("Alloy", "BYTE_COLOR", "CORNER")
    attr.data.foreach_set("color", rgba.ravel())
    mesh.color_attributes.active_color = attr
    mesh.update()


def clad(kit):
    groups = assemblies(bpy.context.scene)
    images = mill_stock()
    skins = (
        plate_material("OrbitalSteel", images, 0.63, 0.702),
        plate_material("Machined", images, 0.928, 0.407),
    )
    for obj in groups.values():
        plate_colours(kit, obj.data, skins)
    return groups


def export(k, out):
    camera_independent(k)
    groups = clad(k)
    bpy.context.scene.cycles.device = "CPU"
    path = trace(groups, set(groups), out, 72, size=2048)
    bind(path, groups)
    prepare_tangents(groups.values(), "Sheet")
    # A sheet combines a colour texture with vertex pigmentation. Export the
    # named channel explicitly: automatic material discovery can leave a white
    # COLOR_0 before the alloy on COLOR_1 in that node arrangement.
    bpy.ops.export_scene.gltf(
        filepath=str(out / "terminal.glb"),
        export_format="GLB",
        export_yup=True,
        export_materials="EXPORT",
        export_lights=False,
        export_cameras=False,
        export_animations=False,
        export_skins=False,
        export_texcoords=True,
        export_tangents=True,
        export_extras=True,
        export_vertex_color="NAME",
        export_vertex_color_name="Alloy",
        export_all_vertex_colors=False,
    )
