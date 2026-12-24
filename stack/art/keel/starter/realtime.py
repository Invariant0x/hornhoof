"""Package the cabin and a separate dry-fit gauge. No camera, rigs or sky in the glTF."""

from collections import defaultdict

import bpy

from surface import sheet

# The stable identities are the unit of removal. A pod or chair may not bake
# a ghost shadow onto the deck when a captain lifts it off its mounting plate.
FRAME = {"Bow", "PortWall", "StarboardWall", "Hull", "Floor", "AftWall", "HatchL", "HatchR", "HatchAft"}


def assemblies(scene):
    parts = defaultdict(list)
    for ob in scene.objects:
        if ob.type == "MESH":
            parts[ob["assembly"]].append(ob)
    groups = {}
    bpy.ops.object.select_all(action="DESELECT")
    for name, objects in parts.items():
        active = objects[0]
        for ob in objects:
            ob.select_set(True)
        bpy.context.view_layer.objects.active = active
        if len(objects) > 1:
            bpy.ops.object.join()
        active.select_set(False)
        active.name = name
        active.data.name = name
        sheet(active.data)
        groups[name] = active
    return groups


def camera_independent(k):
    # Restrict the portable material to glTF 2.0 PBR properties. High-frequency
    # relief stays in the Blender source and is sampled on the web at 1.10 m.
    for key, m in k.palette.materials.items():
        c, metal, roughness, glow, kind = k.palette.defs[key]
        tree = m.node_tree
        tree.nodes.clear()
        out = tree.nodes.new("ShaderNodeOutputMaterial")
        bs = tree.nodes.new("ShaderNodeBsdfPrincipled")
        tree.links.new(bs.outputs[0], out.inputs[0])
        bs.inputs["Base Color"].default_value = (*c, 1.0)
        bs.inputs["Metallic"].default_value = metal
        bs.inputs["Roughness"].default_value = roughness
        if glow:
            bs.name = "Lamp"
            bs.inputs["Emission Color"].default_value = (*c, 1.0)
            bs.inputs["Emission Strength"].default_value = glow
        if kind == "glass":
            bs.inputs["Alpha"].default_value = 0.26 if key == "glass" else 0.15
            m.surface_render_method = "BLENDED"


def prepare_tangents(objects, uv_name):
    """MikkTSpace follows the UV set of the normal map. Only split n-gons on the export copy."""
    for obj in objects:
        bpy.context.view_layer.objects.active = obj
        modifier = obj.modifiers.new("Tangent export", "TRIANGULATE")
        modifier.min_vertices = 5
        modifier.ngon_method = "CLIP"
        if hasattr(modifier, "keep_custom_normals"):
            modifier.keep_custom_normals = True
        bpy.ops.object.modifier_apply(modifier=modifier.name)
        maps = obj.data.uv_layers
        maps.active = maps["Sheet" if obj.get("assembly") == "Glass" else uv_name]
        maps.active.active_render = True


def write(path, objects, *, relief=False):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    if relief:
        prepare_tangents(objects, "ContactUV")
    bpy.ops.export_scene.gltf(
        filepath=str(path),
        use_selection=True,
        export_format="GLB",
        export_yup=True,
        export_materials="EXPORT",
        export_lights=False,
        export_cameras=False,
        export_animations=False,
        export_skins=False,
        export_texcoords=True,
        export_tangents=relief,
        export_extras=True,
    )
    print("Saved", path.name, path.stat().st_size, flush=True)


def export(k, args, groups=None):
    scene = bpy.context.scene
    if groups is None:
        groups = assemblies(scene)
    camera_independent(k)
    if args.rays:
        import contact

        settings = {"padding": 1.9, "quality": 94, "fit_uv": True} if args.retopo else {}
        path = contact.trace(groups, FRAME, args.out, args.rays, **settings)
        contact.bind(path, groups)
        if args.retopo:
            from detail_bake import transfer

            transfer(groups, args.out)
            bpy.ops.file.pack_all()
            bpy.ops.wm.save_as_mainfile(filepath=str(args.out / "Keel-01.game.blend"), compress=True)
    if "Gauge" in groups:
        write(args.out / "Gauge.glb", [groups.pop("Gauge")])
    write(args.out / "Keel-01.glb", groups.values(), relief=bool(args.retopo and args.rays))


def inspect(out, apple, packed=False):
    """Repeat the actual mechanical tests after material splitting, UV seams and axis conversion."""
    from flightcheck import verify
    import json

    bpy.ops.wm.read_factory_settings(use_empty=True)
    suffix = ".web.glb" if packed else ".glb"
    for part in ("Keel-01", "Gauge"):
        result = bpy.ops.import_scene.gltf(filepath=str(out / (part + suffix)), merge_vertices=False)
        if "FINISHED" not in result:
            raise RuntimeError(f"Cannot load {part}{suffix}")
    scene = bpy.context.scene
    pieces = [ob for ob in scene.objects if ob.type == "MESH"]
    expected = json.loads((out / "triangles.json").read_text())
    actual = {}
    for ob in pieces:
        ob.data.calc_loop_triangles()
        name = ob["assembly"]
        actual[name] = actual.get(name, 0) + len(ob.data.loop_triangles)
    if actual != expected:
        raise ValueError("Assembly or triangle count changed during export")
    if packed:
        from mesh_check import check_lightmap, check_triangles

        for ob in pieces:
            check_triangles(ob.data, 1 if ob["assembly"] in ("Gauge", "Glass") else 2)
        check_lightmap([ob.data for ob in pieces])
    observations = verify()
    print("Re-imported GLB", len(actual) - 1, "assemblies plus gauge", observations["passage_lengths"])
    if not apple:
        return
    for obj in pieces:
        if obj["assembly"] == "Gauge":
            bpy.data.objects.remove(obj, do_unlink=True)
    bpy.ops.wm.usd_export(
        filepath=str(out / "Keel-01.usdz"),
        export_animation=False,
        export_custom_properties=False,
        export_lights=False,
        export_cameras=False,
        generate_preview_surface=True,
        convert_orientation=True,
        export_global_forward_selection="NEGATIVE_Z",
        export_global_up_selection="Y",
        convert_world_material=False,
    )
