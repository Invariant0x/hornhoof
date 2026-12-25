"""One optical rig for the Blender model, with reconstruction and inspection angles."""

from dataclasses import dataclass
from surface import MODELS
import bpy
from mathutils import Vector
from materials import linear
from atmosphere import night, exhaust, planet


@dataclass(frozen=True)
class Shot:
    eye: tuple
    target: tuple
    width: float
    aspect: float = 1.60
    closed: bool = False
    ortho: bool = False
    clear: tuple = ()
    aperture: float = 0.0


SHOTS = {
    "cut": Shot((0, -30, 45), (0, -1.43, 0.89), 8.46, 0.55),
    "open": Shot((18, -14, 23), (0, -1.05, 0.72), 18.90, 1.445),
    "deck": Shot((9, -15, 21), (0, -1.24, 0.80), 16.8, 1.015),
    "closed": Shot((17, -15, 11), (0, -1.18, 0.86), 19.49, 1.685, True),
    "nose": Shot((13, 19, 7.2), (0, -0.26, 1.01), 16.5, 1.57, True),
    "stern": Shot((7, -18, 4.25), (0, -2, 0.72), 11.3, 1.83, True),
    "underside": Shot((-15, -15, -9), (0, -1.04, 0.48), 19.42, 1.60, True),
    "top": Shot((0, -0.62, 25), (0, -0.62, 0), 8.6, 0.54, False, True),
    "roof": Shot((0, -0.62, 25), (0, -0.62, 0), 8.6, 0.54, True, True),
    "front": Shot((0, 16, 1.23), (0, 2, 1.23), 7.6, 1.44, True, True),
    "dockL": Shot((-7.72, 2.65, 2.68), (-2.33, 0, 1.16), 5.05, 1.47, True),
    "dockR": Shot((7.72, -2.65, 2.68), (2.33, 0, 1.16), 5.05, 1.47, True),
    "dockAft": Shot((1.3, -13.9, 2.53), (0, -6.35, 1.24), 6.76, 1.55, True),
    "aft": Shot((0, -16, 0.96), (0, -3, 0.96), 7.61, 1.45, True, True),
    "port": Shot((-16, -0.92, 1), (0, -0.92, 1), 16.0, 2.38, True, True),
    "starboard": Shot((16, -0.92, 1), (0, -0.92, 1), 16.0, 2.38, True, True),
    "cockpit": Shot((0.98, 1.93, 2.05), (0, 4.34, 0.93), 3.86, 1.46, False, False, (), 6.3),
    "pilot": Shot((0.032, 3.62, 1.205), (0.032, 5.02, 1.076), 2.86, 1.67, True),
    "console": Shot((-0.11, 3.52, 1.97), (0.23, 4.61, 0.96), 2.34, 1.62, False, False, (), 5.6),
    "cryo": Shot((-0.49, 0.16, 3.42), (1.56, 2.5, 0.87), 3.74, 1.26, False, False, (), 4.2),
    "suit": Shot((-0.83, -0.82, 1.81), (1.6, -2.36, 1.24), 3.22, 1.10, True),
    "berth": Shot((1.005, -1.31, 1.83), (-1.47, -3.67, 0.82), 4.91, 1.6, True),
    "along": Shot((0.89, -5.41, 1.52), (-0.29, -0.48, 1.04), 6.88, 1.79, True),
    "cabin": Shot((1.15, -3.42, 1.49), (-1.51, -3.22, 0.83), 5.15, 1.72, True),
    "table": Shot((0.14, -1.0, 1.31), (-1.45, -1.894, 0.84), 2.143, 1.44, True),
    "water": Shot((1.12, 0.92, 1.73), (-1.57, 2.36, 0.91), 3.5, 1.3, True),
    "supply": Shot((-0.15, -3.21, 1.44), (1.55, -4.32, 0.78), 2.41, 1.4, True),
    "hatch": Shot((6.16, -2.23, 1.92), (2.40, 0, 1.12), 4.14, 1.42, True, False, (), 7.1),
    "turbine": Shot((3.71, -10.29, 2.31), (1.53, -7.01, 0.55), 4.78, 1.52, True, False, (), 7.1),
    "engines": Shot((3.67, -13.8, 3.45), (0, -6.37, 0.98), 8.96, 1.58, True),
    "mounts": Shot(
        (3.67, -13.8, 3.45), (0, -6.37, 0.98), 8.96, 1.58, True, False, ("EngineL", "EngineR", "Plume")
    ),
    "aisle": Shot((0.05, -5.6, 1.64), (0.02, 2.87, 1.07), 10.9, 1.75, True),
    "bare": Shot(
        (0, -30, 45),
        (0, -1.43, 0.89),
        8.46,
        0.55,
        False,
        False,
        (
            "Helm",
            "Seat",
            "Nook",
            "Bunk",
            "Table",
            "Keepsakes",
            "RawSupplies",
            "Cargo",
            "Emergency",
            "Cryo",
            "Eva",
            "Service",
        ),
    ),
    "fitted": Shot(
        (0, -30, 45),
        (0, -1.43, 0.89),
        8.46,
        0.55,
        False,
        False,
        ("RawSupplies", "Keepsakes", "Cargo", "Emergency"),
    ),
}


def point_to(obj, target):
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()


def area(label, pos, target, width, height, color, power):
    data = bpy.data.lights.new(label, "AREA")
    data.shape = "RECTANGLE"
    data.size = width
    data.size_y = height
    data.color = linear(color)
    data.energy = power
    obj = bpy.data.objects.new(label, data)
    obj.location = pos
    obj.visible_transmission = False
    point_to(obj, target)
    bpy.context.collection.objects.link(obj)
    return obj


def light_rig(scene):
    camera = bpy.data.objects.new("Optic", bpy.data.cameras.new("Optic"))
    bpy.context.collection.objects.link(camera)
    scene.camera = camera
    scene.world = bpy.data.worlds.new("Outer belt")
    scene.world.use_nodes = True
    tree = scene.world.node_tree
    bg = tree.nodes.get("Background")
    bg.inputs[1].default_value = 0.91
    sky = tree.nodes.new("ShaderNodeTexEnvironment")
    resource = MODELS / "deepspace.jpg"
    sky.image = bpy.data.images.load(str(resource.resolve()))
    coords = tree.nodes.new("ShaderNodeTexCoord")
    spin = tree.nodes.new("ShaderNodeMapping")
    spin.inputs["Rotation"].default_value = (0.5, 1.1, 0.24)
    tree.links.new(coords.outputs["Generated"], spin.inputs[0])
    tree.links.new(spin.outputs[0], sky.inputs[0])
    rays = tree.nodes.new("ShaderNodeLightPath")
    color = tree.nodes.new("ShaderNodeMixRGB")
    color.inputs[1].default_value = (0.032, 0.046, 0.078, 1)
    night(tree, sky, rays, color)
    tree.links.new(color.outputs[0], bg.inputs[0])
    for lamp in scene.objects:
        if lamp.type == "LIGHT":
            lamp.visible_transmission = False
        if lamp.type == "LIGHT" and lamp.get("assembly") in {"PortWall", "StarboardWall", "Helm", "Bow", "Eva"}:
            lamp.data.energy *= 3.5
            lamp.data.color = linear("ff9b3d")
    for x in (-1.265, 1.265):
        for y in (-3.51, -0.12, 3.04):
            panel = area("Deck light", (x, y, 2.454), (x * 0.63, y, 0.05), 0.183, 2.18, "ffbd7d", 17)
            panel["assembly"] = "Roof"
    area("Sunline", (-7, 4, 10), (0, 0, 0.3), 5.4, 12, "ffe3cd", 1410)
    area("Ice bounce", (7.1, -0.5, 4.1), (0, 0.2, 0.6), 2.2, 13, "c2d3ef", 685)
    area("Rim", (-1, 8.8, 3.6), (0, 1, 1), 7, 0.8, "d2e7ff", 555)
    area("Aft bounce", (1, -11, 3.6), (0, -5, 0.7), 7, 1.35, "ffe1c8", 585)
    area("Planet", (-3.8, -0.2, -4.8), (0, 0, -0.1), 4, 9, "a5c4f2", 848)
    area("Line of sight", (0, 4.16, 2.33), (0, 5.17, 1.21), 1.6, 0.2, "ffcb92", 15)
    area("Cabin key", (-0.35, 1.2, 4.4), (0, 1, 0.1), 2.2, 7.2, "ffae5c", 124)
    area("Aft fill", (0.14, -3.24, 3.9), (0, -3.88, 0.1), 2.2, 3.25, "ffae5c", 70)


def optics(scene):
    nodes = bpy.data.node_groups.new("Imaging", "CompositorNodeTree")
    scene.compositing_node_group = nodes
    nodes.interface.new_socket(name="Image", in_out="OUTPUT", socket_type="NodeSocketColor")
    src = nodes.nodes.new("CompositorNodeRLayers")
    glare = nodes.nodes.new("CompositorNodeGlare")
    glare.inputs["Type"].default_value = "Fog Glow"
    glare.inputs["Quality"].default_value = "High"
    glare.inputs["Strength"].default_value = 0.32
    glare.inputs["Threshold"].default_value = 2.5
    glare.inputs["Size"].default_value = 0.42
    out = nodes.nodes.new("NodeGroupOutput")
    nodes.links.new(src.outputs["Image"], glare.inputs["Image"])
    nodes.links.new(glare.outputs["Image"], out.inputs["Image"])


def set_camera(scene, name, width):
    shot = SHOTS[name]
    scene.render.resolution_x = width
    scene.render.resolution_y = round(width / shot.aspect)
    obj = scene.camera
    obj.location = shot.eye
    if shot.eye[:2] == shot.target[:2]:
        obj.rotation_euler = (0, 0, 0)
    else:
        point_to(obj, shot.target)
    lens = obj.data
    lens.sensor_fit = "HORIZONTAL"
    lens.type = "ORTHO" if shot.ortho else "PERSP"
    lens.ortho_scale = shot.width
    lens.clip_end = 900
    lens.clip_start = 0.03
    d = (Vector(shot.target) - Vector(shot.eye)).length
    lens.lens = 36 * d / shot.width
    lens.dof.use_dof = bool(shot.aperture)
    lens.dof.focus_distance = d
    if shot.aperture:
        lens.dof.aperture_fstop = max(11.0, shot.aperture)
        lens.dof.aperture_blades = 8
    port = name[4:] if name.startswith("dock") else ""
    for part in scene.objects:
        g = part.get("assembly", "")
        part.hide_render = bool(
            g in shot.clear or (g == "Roof" and not shot.closed) or (g == "Plume" and shot.ortho)
        )
        if g == "Sky":
            part.hide_render = shot not in (SHOTS["cut"], SHOTS["bare"], SHOTS["fitted"])
        if g == "Gauge":
            part.hide_render = not port
            from flightcheck import gauge_transform

            part.matrix_world = gauge_transform(port or "L")
        if g == "Door" + port or (name == "dockAft" and g == "Plume"):
            part.hide_render = True
        if part.type == "LIGHT" and part.name in {"Cabin key", "Aft fill"}:
            part.hide_render = shot.closed


def configure(scene, args):
    scene.render.engine = "CYCLES"
    scene.render.resolution_percentage = 100
    scene.cycles.samples = args.samples
    scene.cycles.volume_step_rate = 0.7
    scene.cycles.max_bounces = 7
    scene.cycles.diffuse_bounces = 3
    scene.cycles.glossy_bounces = 3
    scene.cycles.transmission_bounces = 6
    scene.cycles.sample_clamp_indirect = 5.0
    scene.cycles.use_denoising = True
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.032 if args.samples < 32 else 0.012
    if not args.draft and not args.cpu:
        prefs = bpy.context.preferences.addons["cycles"].preferences
        if prefs.get_devices_for_type("METAL"):
            prefs.compute_device_type = "METAL"
            for dev in prefs.devices:
                dev.use = dev.type == "METAL"
            scene.cycles.device = "GPU"
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "AgX - Medium High Contrast"
    scene.view_settings.exposure = -0.05
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.use_persistent_data = True
    scene.render.film_transparent = False


def shoot(args):
    scene = bpy.context.scene
    configure(scene, args)
    light_rig(scene)
    optics(scene)
    if not args.part or args.part == "drives":
        exhaust()
        if not args.part:
            planet(SHOTS["cut"])
    for name in filter(None, args.view.split(",")):
        set_camera(scene, name, args.width)
        scene.render.filepath = str(args.out / f"{name}.png")
        bpy.ops.render.render(write_still=True)
    if args.blend:
        from source import save

        set_camera(scene, "closed", args.width)
        save(scene, args.out)
