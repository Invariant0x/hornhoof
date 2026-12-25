recipe("bake.py")
recipe("plating.py")
objs = []
preview = os.getenv("SURVEY")
for name, a in groups.items():
    o = a.make(name)
    o.visible_shadow = name in ("Deck", "Cabin", "Refit") or name.startswith("Room")
    if preview and name in ("Cover", "Lid"):
        o.hide_render = True
    o.select_set(True)
    objs.append(o)
bpy.context.view_layer.objects.active = objs[0]
if os.getenv("SIMPLE"):
    for o in objs:
        o.data.materials.clear()
    bpy.ops.export_scene.gltf(
        filepath=str(out / "raw.glb"),
        use_selection=True,
        export_format="GLB",
        export_vertex_color="ACTIVE",
        export_yup=True,
        export_lights=False,
        export_cameras=False,
    )
    sys.exit(0)

if preview:
    camera = bpy.data.cameras.new("Survey")
    cam = bpy.data.objects.new("Survey", camera)
    bpy.context.scene.collection.objects.link(cam)
    scene.camera = cam
    cam.location = V((-sin(0.55) * cos(0.471) * 72, -cos(0.55) * cos(0.471) * 72, 1 + 72 * sin(0.471)))
    cam.rotation_euler = (V((0, 0, 1)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    camera.lens = 72 * 72 / 1672 * 36
    if extension:
        target = V((-7.0, -0.39, 1))
        cam.location = target + V(
            (-sin(0.43) * cos(0.599) * 125, -cos(0.43) * cos(0.599) * 125, 125 * sin(0.599))
        )
        cam.rotation_euler = (target - cam.location).to_track_quat("-Z", "Y").to_euler()
        camera.lens = 125 / 67 * 36
    scene.render.resolution_x = 1672
    scene.render.resolution_y = 941
    scene.render.resolution_percentage = size
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(out / "survey.png")
    bpy.ops.render.render(write_still=True)
    sys.exit(0)


# The transfer gallery and the closed pilot bulkhead occupy the same socket,
# but never at the same time. Bake the gallery in an identical light rig off
# to one side. A hidden door frame must not cast a permanent shadow on either
# the closed bulkhead or the pilot deck. Restore the exact vertices for glTF.
def isolate_gallery(label, objects):
    restore = []
    fixtures = []
    if label == "lid":
        return restore, fixtures
    # The adjacent berth's lintel overlaps the service bulkhead only when
    # installed. Give the removable panel its own copy of the light rig.
    shifts = [] if extension else [54.0, 108.0] if label == "keel" else [54.0]
    # Moving a desk must not uncover its shadow in the old spot. Separate
    # the tagged islands for the duration of this bake, retaining the same
    # lighting rig and the furniture's own contact shading.
    moving = [
        obj for obj in objects
        if any(0 < tag[3] <= 63 for tag in groups[obj.name].tags)
    ]
    if moving:
        shifts.append(162.0)
    if not shifts:
        return restore, fixtures
    for obj in objs:
        group = groups[obj.name]
        tags = np.asarray(group.tags)
        delta = np.where(tags[:, 0] == SPINE, 54.0, 0.0)
        if not extension and label == "keel":
            delta[(tags[:, 0] == 1) & (tags[:, 1] == 128 + SPINE)] = shifts[1]
        if obj in moving:
            delta[tags[:, 3] <= 63] = 162.0
        if not np.any(delta):
            continue
        vs = obj.data.vertices
        original = np.empty((len(vs), 3), dtype=np.float32)
        vs.foreach_get("co", original.ravel())
        offset = original.copy()
        offset[:, 0] += delta
        vs.foreach_set("co", offset.ravel())
        obj.data.update()
        restore.append((obj, original))
    for light in list(scene.objects):
        if light.type != "LIGHT" or light.data.type == "SUN":
            continue
        for shift in shifts:
            duplicate = light.copy()
            scene.collection.objects.link(duplicate)
            duplicate.location.x += shift
            fixtures.append(duplicate)
    return restore, fixtures


# Each UV set gets its own image and the same physical light sources.
# Cabinets, tea ware and the helm no longer share texels with 4 whole hulls.
def atlas(objects, label, resolution, rays):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.hide_render = (o.name == "Refit") != (label == "refit")
    for o in objects:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    print("UV start", label, [(o.name, len(o.data.polygons)) for o in objects], flush=True)
    source_positions = {}
    for o in objects:
        requests = groups[o.name].uv_ranges
        if not requests:
            continue
        vs = o.data.vertices
        original = np.empty((len(vs), 3), dtype=np.float32)
        vs.foreach_get("co", original.ravel())
        source_positions[o.name] = original
        weighted = original.copy()
        for first, last, factor in requests:
            region = original[first:last]
            if len(region) == 0:
                continue
            pivot = region.mean(axis=0)
            weighted[first:last] = pivot + (region - pivot) * factor
        vs.foreach_set("co", weighted.ravel())
        o.data.update()
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(
        angle_limit=1.18,
        island_margin=0.00065 if label == "fixtures" else max(0.00043, 1.75 / resolution),
        margin_method="FRACTION",
        rotate_method="AXIS_ALIGNED_Y",
        area_weight=0.42,
        scale_to_bounds=True,
    )
    bpy.ops.object.mode_set(mode="OBJECT")
    for o in objects:
        if o.name in source_positions:
            o.data.vertices.foreach_set("co", source_positions[o.name].ravel())
            o.data.update()
    source_positions.clear()
    path = out / (label + ".jpg")
    fingerprint = pass_hash(objects, label, resolution, rays)
    if not complete_bake(path, fingerprint):
        nodes = []
        for m in mats:
            nt = m.node_tree
            tex = nt.nodes.new("ShaderNodeTexImage")
            nodes.append((nt, tex))
        scene.render.bake.use_clear = True
        scene.render.bake.margin = 3 if label == "fixtures" else 2
        scene.render.bake.margin_type = "EXTEND"
        scene.render.bake.target = "IMAGE_TEXTURES"
        scene.cycles.samples = rays
        restore, fixtures = isolate_gallery(label, objects)
        print("Baking", label, resolution, rays, flush=True)
        with light_rig(objects, label):
            image = bake_tiles(objects, label, resolution, nodes, fingerprint)
        for obj, original in restore:
            obj.data.vertices.foreach_set("co", original.ravel())
            obj.data.update()
        for duplicate in fixtures:
            bpy.data.objects.remove(duplicate, do_unlink=True)
        scene.render.image_settings.file_format = "JPEG"
        scene.render.image_settings.quality = 99 if label == "fixtures" else 97
        scene.render.image_settings.color_mode = "RGB"
        publish_bake(path, image, fingerprint)
        for nt, tex in nodes:
            nt.nodes.remove(tex)
        bpy.data.images.remove(image)
    else:
        print("Restored map", label, flush=True)
    mat = bpy.data.materials.new("Keel · " + label)
    mat.use_nodes = True
    nt = mat.node_tree
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = bpy.data.images.load(str(path))
    nt.links.new(tex.outputs[0], nt.nodes["Principled BSDF"].inputs["Base Color"])
    return mat


# Keep the pressure shell and the original pilot materials independent. Each
# fitted room now has its own light bake. Its resolution no longer depends
# on how many other departments happen to be in the shipyard catalogue.
batches = [([o for o in objs if o.name in ("Deck", "Caps", "Cover")], "keel", size, samples)]
batches.append(([o for o in objs if o.name == "Lid"], "lid", min(size, 4096), samples))
for o in objs:
    if o.name.startswith("Room"):
        number = int(o.name[4:])
        resolution = {3: 3840, 10: 3456, 13: 3328, 17: 3200, 24: 2048}.get(number, 2880)
        batches.append(([o], o.name.lower(), min(size, resolution), max(14, samples)))
if not extension:
    batches.extend(
        [
            ([o for o in objs if o.name == "Cabin"], "fixtures", min(size, 4096), max(16, samples)),
            ([o for o in objs if o.name == "Refit"], "refit", min(size, 2048), max(14, samples)),
        ]
    )
# One map can be rebuilt for QA without regenerating the entire library.
# This is a partial model: the shared shell still lives in the keel atlas.
only = os.getenv("KEEL_PASS")
if only:
    batches = [batch for batch in batches if batch[1] in only.split(",")]
    if not batches:
        raise ValueError("No such atlas for this assembly")
prepared = [
    (objects, atlas(objects, label, resolution, rays)) for objects, label, resolution, rays in batches
]
bpy.ops.object.select_all(action="DESELECT")
outer_finishes = {
    iron: 1, plate: 1, rib: 1, heavy: 2, blue: 2,
    paint: 3, gold: 3, stripe: 3, brass: 4, foil: 4,
    coal: 5, black: 6, rubber: 6, cord: 6, port: 7, glass: 7,
}
for batch, mat in prepared:
    for o in batch:
        plate_uv(o, groups[o.name], plan, outer_finishes)
        o.hide_render = False
        o.select_set(True)
        o.data.materials.clear()
        o.data.materials.append(mat)
bpy.context.view_layer.objects.active = objs[0]
bpy.ops.export_scene.gltf(
    filepath=str(out / "keel.glb"),
    use_selection=True,
    export_format="GLB",
    export_yup=True,
    export_lights=False,
    export_cameras=False,
    export_vertex_color="ACTIVE",
    export_keep_originals=True,
    export_image_format="JPEG",
    export_jpeg_quality=99,
)
recipe("embed.py")
embed(out)
print("OK", flush=True)
