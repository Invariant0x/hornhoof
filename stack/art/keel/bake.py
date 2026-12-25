"""Low-memory Cycles baking in atlas space. Loaded by export.py."""

import hashlib
import time


def recipe_hash():
    mark = hashlib.sha256(bpy.app.version_string.encode())
    for filename in sorted(here.glob("*.py")):
        mark.update(filename.read_bytes())
    mark.update((flight.parents[2] / "shipyard/contract/plan.json").read_bytes())
    mark.update((flight / "assets/models/steel.png").read_bytes())
    return mark.digest()


source_hash = recipe_hash()


def pass_hash(objects, label, resolution, rays):
    # A changed UV layout must never reuse a previous light map.
    mark = hashlib.sha256(source_hash)
    mark.update(f"{label}.{resolution}.{rays}.{scene.cycles.device}".encode())
    for obj in objects:
        data = obj.data.uv_layers.active.data
        uv = np.empty(len(data) * 2, dtype=np.float32)
        data.foreach_get("uv", uv)
        mark.update(uv.tobytes())
    return mark.hexdigest()


def complete_bake(path, fingerprint):
    state = path.with_suffix(".done")
    return (
        os.getenv("RESUME")
        and state.is_file()
        and path.is_file()
        and state.read_text() == fingerprint + " " + hashlib.sha256(path.read_bytes()).hexdigest()
    )


def publish_bake(path, image, fingerprint):
    temp = path.with_suffix(".tmp.jpg")
    image.save_render(str(temp), scene=scene)
    temp.replace(path)
    path.with_suffix(".done").write_text(fingerprint + " " + hashlib.sha256(path.read_bytes()).hexdigest())
    # Completed maps replace their intermediate tiles. Only a single
    # interrupted atlas needs additional scratch disk space.
    cache = out / (".tiles-" + path.stem)
    if cache.is_dir():
        for tile in cache.glob("*.npy"):
            tile.unlink()
        cache.rmdir()


def occluder(name, owner, shadow=True):
    # Only permanent faces may cast a shadow onto an interchangeable wall.
    # A filtered copy is used for indirect rays and is never exported.
    source = groups[name]
    keep = []
    lut = {}
    surface = Assembly()
    for i, face in enumerate(source.faces):
        room, other, code, furniture = source.tags[face[0]]
        if other or (owner and room != owner) or code // 16 == 15 or furniture <= 63:
            continue
        keep.append(i)
        surface.faces.append(tuple(lut.setdefault(j, len(lut)) for j in face))
    if not keep:
        return
    surface.verts = [source.verts[j] for j in lut]
    surface.tags = [source.tags[j] for j in lut]
    surface.ids = [source.ids[i] for i in keep]
    surface.smooth = {j for j, i in enumerate(keep) if i in source.smooth}
    obj = surface.make("Shadow " + name)
    obj.visible_camera = False
    obj.visible_shadow = shadow
    return obj


@contextmanager
def light_rig(objects, label):
    # The factory layout is not the only possible layout. Keep neighbouring
    # modules, their removable equipment and lights out of a room's bake.
    saved = []
    helpers = []
    sunlight = {}
    lamps = []
    deck_lights = []
    receivers = None
    owner = int(label[4:]) if extension and label.startswith("room") else 0
    try:
        if label == "keel" and not extension:
            # Two broad practical lights sit above the removable ceiling
            # so that their penumbrae reach the desk and helm. The overhead
            # metal must receive only the exterior rig, even during a bake.
            receivers = bpy.data.collections.new("Below the ceiling")
            for obj in objects:
                if obj.name != "Cover":
                    receivers.objects.link(obj)
            for light in list(scene.objects):
                if light.type == "LIGHT" and light.get("deck_only"):
                    deck_lights.append(light)
                    light.light_linking.receiver_collection = receivers
        for o in objs:
            saved.append((o, o.hide_render, o.visible_shadow, o.visible_diffuse, o.visible_glossy))
            if label == "lid":
                o.hide_render = o.name != "Lid"
                o.visible_shadow = True
            elif owner and o not in objects:
                o.hide_render = True
                if o.name in ("Deck", "Cover"):
                    helpers.append(occluder(o.name, owner, o.visible_shadow))
            elif label == "keel" and (o.name.startswith("Room") or o.name == "Cabin"):
                if any(t[1] or t[3] <= 63 for t in groups[o.name].tags):
                    o.hide_render = True
                    helpers.append(occluder(o.name, 0))
        if owner or label == "lid":
            for light in list(scene.objects):
                if label == "lid" and light.type == "LIGHT" and light.data.type == "SUN":
                    if light.data not in sunlight:
                        sunlight[light.data] = light.data.energy, light.data.angle
                        # One large, cold key and a weak, warm reflected fill.
                        # Surface contacts have a real penumbra even at noon.
                        light.data.energy *= 2.25 if light.location.z > 10 else 0.36
                        light.data.angle = 0.091
                if light.type == "LIGHT" and (
                    (label == "lid" and light.data.type != "SUN")
                    or (owner and light.get("owner", 0) not in (0, owner))
                ):
                    lamps.append((light, light.hide_render))
                    light.hide_render = True
        yield
    finally:
        for light, (power, angle) in sunlight.items():
            light.energy, light.angle = power, angle
        for light in deck_lights:
            light.light_linking.receiver_collection = None
        if receivers:
            bpy.data.collections.remove(receivers)
        for obj, hidden, shadows, diffuse, glossy in saved:
            obj.hide_render = hidden
            obj.visible_shadow = shadows
            obj.visible_diffuse = diffuse
            obj.visible_glossy = glossy
        for obj, hidden in lamps:
            obj.hide_render = hidden
        for helper in helpers:
            if helper:
                mesh = helper.data
                bpy.data.objects.remove(helper, do_unlink=True)
                bpy.data.meshes.remove(mesh)


def bake_tiles(objects, label, resolution, image_nodes, fingerprint):
    # Work at final texel density throughout. The border belongs to both
    # tiles while rendering so dilation and denoising see beyond every seam.
    limit = max(256, int(os.getenv("KEEL_TILE", "960")))
    parts = math.ceil(resolution / limit)
    block = math.ceil(resolution / parts)
    pad = 16 if parts > 1 else 0
    side = block + pad * 2
    cache = out / (".tiles-" + label)
    cache.mkdir(exist_ok=True)
    t0 = time.monotonic()
    source = {}
    for obj in objects:
        uv = obj.data.uv_layers.active.data
        coords = np.empty((len(uv), 2), dtype=np.float32)
        uv.foreach_get("uv", coords.ravel())
        source[obj] = coords
    tile = bpy.data.images.new(label + "_part", width=side, height=side, float_buffer=True, alpha=False)
    for nt, tex in image_nodes:
        tex.image = tile
        nt.nodes.active = tex
    # Half precision for the stitching buffer only. Cycles and the display
    # transform still receive full, scene-linear floats and one JPEG encode.
    stitched = np.empty((resolution, resolution, 4), dtype=np.float16)
    pixels = np.empty((side, side, 4), dtype=np.float32)
    try:
        for row in range(parts):
            for col in range(parts):
                x, y = block * col, block * row
                width, height = min(block, resolution - x), min(block, resolution - y)
                saved = cache / f"{fingerprint}-{side}-{x}-{y}.npy"
                region = stitched[y : y + height, x : x + width]
                if os.getenv("RESUME") and saved.is_file():
                    try:
                        previous = np.load(saved, allow_pickle=False)
                        if (
                            previous.shape == region.shape
                            and previous.dtype == region.dtype
                            and np.isfinite(previous).all()
                        ):
                            region[:] = previous
                            print("Restored", label, row * parts + col + 1, flush=True)
                            del previous
                            continue
                    except (ValueError, OSError, EOFError):
                        pass
                delta = np.array((x - pad, y - pad), dtype=np.float32)
                for obj, coords in source.items():
                    current = (coords * resolution - delta) / side
                    obj.data.uv_layers.active.data.foreach_set("uv", current.ravel())
                    obj.data.update()
                print("Bake tile", label, row * parts + col + 1, "/", parts * parts, side, flush=True)
                bpy.ops.object.bake(
                    type="COMBINED",
                    pass_filter={"EMIT", "DIRECT", "INDIRECT", "DIFFUSE", "GLOSSY"},
                    margin=scene.render.bake.margin,
                )
                tile.pixels.foreach_get(pixels.ravel())
                if not np.isfinite(pixels).all():
                    raise ArithmeticError("Invalid light values")
                region[:] = pixels[pad : pad + height, pad : pad + width]
                scratch = cache / "working.npy"
                np.save(scratch, region, allow_pickle=False)
                scratch.replace(saved)
                print(
                    "Saved tile",
                    label,
                    row * parts + col + 1,
                    round(time.monotonic() - t0, 2),
                    "s",
                    flush=True,
                )
    finally:
        for obj, coords in source.items():
            obj.data.uv_layers.active.data.foreach_set("uv", coords.ravel())
            obj.data.update()
        for nt, tex in image_nodes:
            tex.image = None
        bpy.data.images.remove(tile)
    image = bpy.data.images.new(
        label + "_baked", width=resolution, height=resolution, float_buffer=True, alpha=False
    )
    image.pixels.foreach_set(stitched.astype(np.float32).ravel())
    image.update()
    return image
