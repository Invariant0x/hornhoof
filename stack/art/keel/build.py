"""Build the two cutaway decks of Keel. Blender 5.2, metres, +X points towards the bow.
Run blender --background --factory-startup --python build.py -- <output-dir> [size] [samples].
"""

import bpy, math, sys, os, random, pathlib, json, numpy as np
from contextlib import contextmanager
from mathutils import Vector
from math import pi, sin, cos, tau
from collections import defaultdict

here = pathlib.Path(__file__).resolve().parent
args = sys.argv[sys.argv.index("--") + 1 :]
out = pathlib.Path(args[0])
out.mkdir(exist_ok=True, parents=True)
size = int(args[1]) if len(args) > 1 else 4096
samples = int(args[2]) if len(args) > 2 else 10
extension = "--extension" in args
flight = here.parents[2] / "src/slices/directions/ship/flight/ui/web"
plan = json.loads((flight.parents[2] / "shipyard/contract/plan.json").read_text())


def recipe(filename):
    src = here / filename
    exec(compile(src.read_text(), str(src), "exec"), globals())


bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.samples = samples
scene.cycles.max_bounces = 3
scene.cycles.diffuse_bounces = 2
scene.cycles.glossy_bounces = 1
scene.cycles.use_denoising = True
scene.cycles.use_adaptive_sampling = True
scene.cycles.sample_clamp_indirect = 3
scene.render.threads_mode = "FIXED"
scene.render.threads = int(os.getenv("KEEL_THREADS", "6"))
if os.getenv("METAL"):
    prefs = bpy.context.preferences.addons["cycles"].preferences
    prefs.compute_device_type = "METAL"
    prefs.get_devices()
    for dev in prefs.devices:
        dev.use = dev.type == "METAL"
    scene.cycles.device = "GPU"
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"
scene.view_settings.exposure = 0.24
scene.world = bpy.data.worlds.new("Interstellar light")
scene.world.use_nodes = True
scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.041, 0.057, 0.094, 1)
scene.world.node_tree.nodes["Background"].inputs[1].default_value = 1.1
rng = random.Random(72)
rand = rng.random
V = Vector


def rgb(hex):
    return tuple((int(hex[i : i + 2], 16) / 255) ** 2.2 for i in (0, 2, 4)) + (1.0,)


plates = bpy.data.images.load(str(here.parents[2] / "src/slices/directions/ship/flight/ui/web/assets/models/steel.png"))
mats = []


def material(name, color, m=0, r=0.62, glow=0, patina=False):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    tree = mat.node_tree
    ns = tree.nodes
    p = ns.get("Principled BSDF")
    p.inputs["Base Color"].default_value = rgb(color)
    p.inputs["Roughness"].default_value = r
    p.inputs["Metallic"].default_value = m
    if glow:
        p.inputs["Emission Color"].default_value = rgb(color)
        p.inputs["Emission Strength"].default_value = glow
    if patina:
        src = ns.new("ShaderNodeTexCoord")
        tex = ns.new("ShaderNodeTexImage")
        tex.image = plates
        tex.projection = "BOX"
        tex.projection_blend = 0.16
        mapping = ns.new("ShaderNodeVectorMath")
        mapping.operation = "SCALE"
        # The source plate covers 1.1 m, the same physical tile as the
        # in-flight finish. Keep dirt out of the lighting atlas: at coarse
        # UV density a blown-up rust fleck looks like an opaque stain.
        mapping.inputs["Scale"].default_value = 1 / 1.1
        tree.links.new(src.outputs["Object"], mapping.inputs[0])
        tree.links.new(mapping.outputs[0], tex.inputs[0])
        mix = ns.new("ShaderNodeMixRGB")
        mix.blend_type = "MULTIPLY"
        mix.inputs[0].default_value = 0.23 if m > 0.3 else 0.14
        mix.inputs[1].default_value = rgb(color)
        tree.links.new(tex.outputs[0], mix.inputs[2])
        edge = ns.new("ShaderNodeAttribute")
        edge.attribute_name = "EdgeFinish"
        gain = ns.new("ShaderNodeMath")
        gain.operation = "MULTIPLY_ADD"
        gain.inputs[1].default_value = 0.34 if m > 0.3 else 0.18
        gain.inputs[2].default_value = 1.0
        tree.links.new(edge.outputs["Fac"], gain.inputs[0])
        albedo = ns.new("ShaderNodeVectorMath")
        albedo.operation = "SCALE"
        tree.links.new(mix.outputs[0], albedo.inputs[0])
        tree.links.new(gain.outputs[0], albedo.inputs["Scale"])
        tree.links.new(albedo.outputs[0], p.inputs["Base Color"])
        bump = ns.new("ShaderNodeBump")
        bump.inputs["Strength"].default_value = 0.14
        bump.inputs["Distance"].default_value = 0.002
        tree.links.new(tex.outputs[0], bump.inputs["Height"])
        tree.links.new(bump.outputs["Normal"], p.inputs["Normal"])
    mats.append(mat)
    return len(mats) - 1


iron = material("Blue steel", "615d5b", 0.49, 0.47, 0, True)
coal = material("Charcoal", "373638", 0.49, 0.47, 0, True)
plate = material("Battle scars", "85817d", 0.56, 0.49, 0, True)
rib = material("Machined steel", "a39990", 0.55, 0.43, 0, True)
brass = material("Copper", "b37140", 0.48, 0.46, 0, True)
gold = material("Ochre paint", "eea144", 0.17, 0.52, 0, True)
rubber = material("Rubber", "191d21")
glass = material("Graphite glass", "17293a", 0.3, 0.16)
deck = material("Ferroceramic", "5e534a", 0.19, 0.57, 0, True)
wood = material("Oak", "986844", 0, 0.67, 0, True)
leather = material("Leather", "663e30", 0, 0.66, 0, True)
bedding = material("Wool", "9c8977")
clay = material("Rug", "613125")
linen = material("Canvas", "decba3")
amber = material("Amber", "ff9b39", 0, 0.4, 3)
warm = material("Filament", "ffbd68", 0, 0.45, 7)
teal = material("CRT", "87fff5", 0, 0.5, 2)
sea = material("Dial", "245660", 0, 0.3, 0.4)
cold = material("Plasma", "609fc9", 0, 0.5, 1.1)
greens = [
    material("Leaf " + str(i), c, 0.02, 0.672, 0.182)
    for i, c in enumerate(["426912", "749426", "a8b34c", "769020", "305926"])
]
red = material("Signal", "da4a23", 0, 0.5, 0.38)

foil = material("Foil", "b8b5ae", 0.71, 0.31, 0, True)
timber = material("Dark oak", "80543c", 0.12, 0.58, 0, True)
heavy = material("Worn armour", "47464a", 0.51, 0.52, 0, True)
paint = material("Caution", "dd9b45", 0.28, 0.63, 0, True)
stripe = material("Caution black", "363233", 0.15, 0.55, 0, True)
leaflight = material("Grow lights", "ffd588", 0, 0.41, 8)
blue = material("Blue ceramic", "3e6571", 0.2, 0.44)
cup = material("Enamel", "ceb998", 0.26, 0.32)
chalk = material("Stencil", "c6af90", 0.1, 0.58, 0, True)
black = material("Carbon", "161619", 0.38, 0.55, 0, True)
cord = material("Rubber tread", "252223", 0, 0.65, 0, True)
blanket = material("Worn canvas", "837264", 0, 0.94, 0, True)
pillow = material("Cotton", "d4be94", 0, 0.92, 0, True)
coil = material("Reactor core", "ff8112", 0.33, 0.43, 1.71)
port = material("Pressure glass", "344153", 0.32, 0.22, 0.268, True)


class Assembly:
    def __init__(self):
        self.verts = []
        self.faces = []
        self.ids = []
        self.tags = []
        self.smooth = set()
        self.edges = set()
        self.uv_ranges = []

    def make(self, name):
        mesh = bpy.data.meshes.new(name)
        mesh.from_pydata(self.verts, [], self.faces)
        for m in mats:
            mesh.materials.append(m)
        mesh.polygons.foreach_set("material_index", self.ids)
        if self.smooth:
            flags = np.zeros(len(self.faces), dtype=np.bool_)
            flags[list(self.smooth)] = True
            mesh.polygons.foreach_set("use_smooth", flags)
        mesh.update()
        if self.edges:
            finish = mesh.attributes.new(name="EdgeFinish", type="FLOAT", domain="FACE")
            mask = np.zeros(len(self.faces), dtype=np.float32)
            mask[list(self.edges)] = 1
            finish.data.foreach_set("value", mask)
        # Exact per-triangle identifiers survive mesh packing. They are data, not shading.
        channel = mesh.color_attributes.new(name="Assembly", type="FLOAT_COLOR", domain="POINT")
        channel.data.foreach_set("color", (np.asarray(self.tags, dtype="float32") / 255.0).reshape(-1))
        mesh.color_attributes.active_color = channel
        obj = bpy.data.objects.new(name, mesh)
        scene.collection.objects.link(obj)
        return obj


groups = defaultdict(Assembly)
part = "Frame"
# 27 = transit spine. Codes above 128 hide a cap when its neighbour is attached.
SPINE = 27
unit = 0
gate = 0


def use(number=0, other=0):
    global unit, gate
    unit = number
    gate = other if other >= 0 else 128 - other


def local_owner(x, y):
    if y > 2.45 and x > 1.33:
        return 13
    if y > 5.04 and x < -0.45:
        return 17
    if y > 0.486:
        return SPINE
    return 10 if x < -1.742 else 1


# Polished fixtures and glazed ceramics have distinct specular lobes in flight.
fixture_codes = {}


def surface_code(m):
    if m in fixture_codes:
        return fixture_codes[m]
    if m == leather:
        return 12
    if m == cup:
        return 11
    if m == foil:
        return 10
    if m in (blanket, pillow, clay, bedding, linen):
        return 4
    if m in greens or m in (red,):
        return 5
    if m in (coil, leaflight, amber, teal, warm, cold):
        return 6
    if m in (port, glass):
        return 7
    if m in (wood, timber):
        return 8
    if m in (paint, stripe, gold):
        return 9
    return 1 if part == "Interior" else 2 if part == "Frame" else 3


# High nibble of blue stores an outward wall normal in eighths of a turn.
# Zero is permanent, 15 is a roof. Keeping the original geometry batches
# makes the lighting atlases reusable for all module orientations.
wall_code = 0
detail_density = 0


@contextmanager
def close_surface(density=1.0):
    """Allocate room-atlas texels to a fitting independently of its gate."""
    global detail_density
    previous = detail_density
    detail_density = density
    try:
        yield
    finally:
        detail_density = previous


def wall_direction(tangent):
    return 1 + round((tangent - pi / 2) * 8 / tau) % 8


def put(vs, fs, m):
    cap = part in ("Roof", "South", "Aft")
    if os.getenv("SURVEY"):
        active = set(plan["order"]) | {27} if extension else {1, 10, 13, 17, 27}
        if gate > 128 and gate - 128 in active:
            return
    if part == "Interior" and unit in (1, 10) and gate in (11, 12):
        group_name = "Refit"
    elif part == "Interior" and unit == 1:
        group_name = "Cabin"
    elif part == "Interior" and 1 < unit < SPINE:
        group_name = f"Room{unit:02d}"
    else:
        group_name = (
            "Lid" if part == "Roof" and wall_code == 0 else
            "Cover"
            if cap
            else "Caps"
            if gate > 128 and part != "Interior" and (unit, gate) != (10, 131)
            else "Deck"
        )
    if os.getenv("SURVEY") and group_name == "Refit":
        return
    owner = unit or local_owner(sum(v[0] for v in vs) / len(vs), sum(v[1] for v in vs) / len(vs))
    # RoomXX and Cabin are the existing high-resolution maps. Selection
    # and cut height still depend only on Assembly, never the atlas name.
    density = detail_density
    if density and owner < SPINE and group_name != "Refit":
        group_name = "Cabin" if owner == 1 else f"Room{owner:02d}"
    g = groups[group_name]
    n = len(g.verts)
    if density and density != 1:
        g.uv_ranges.append((n, n + len(vs), density))
    section = wall_code or {"Roof": 15, "North": 3, "South": 7, "Aft": 5, "Bow": 1}.get(part, 0)
    g.tags.extend([(owner, gate, section * 16 + surface_code(m), 255)] * len(vs))
    g.verts.extend(vs)
    g.faces.extend(tuple(i + n for i in f) for f in fs)
    g.ids.extend([m] * len(fs))
    return g


def loft(rings, m, caps=True):
    n = len(rings[0])
    fs = []
    if caps:
        fs = [tuple(range(n - 1, -1, -1)), tuple(range((len(rings) - 1) * n, len(rings) * n))]
    for k in range(len(rings) - 1):
        for i in range(n):
            a = k * n + i
            b = k * n + (i + 1) % n
            fs.append((a, b, b + n, a + n))
    return put([v for ring in rings for v in ring], fs, m)


def corners(w, d, k):
    x = w / 2
    y = d / 2
    k = min(x * 0.85, y * 0.85, k)
    if k <= 0:
        return [(-x, -y), (x, -y), (x, y), (-x, y)]
    return [
        (-x + k, -y),
        (x - k, -y),
        (x, -y + k),
        (x, y - k),
        (x - k, y),
        (-x + k, y),
        (-x, y - k),
        (-x, -y + k),
    ]


def box(x, y, z, w, d, h, m=iron, b=0, a=0, cut=0):
    b = min(w * 0.22, d * 0.22, h * 0.3, b)
    c = cos(a)
    s = sin(a)
    rr = [(-h / 2, b), (-h / 2 + b, 0), (h / 2 - b, 0), (h / 2, b)] if b else [(-h / 2, 0), (h / 2, 0)]
    g = loft(
        [
            [
                (x + u * c - v * s, y + u * s + v * c, z + dz)
                for u, v in corners(w - 2 * e, d - 2 * e, max(cut, b * 1.7) - e if b or cut else 0)
            ]
            for dz, e in rr
        ],
        m,
    )
    if g and b:
        # The two narrow bevel ribbons, not the broad top or end caps.
        end = len(g.faces)
        g.edges.update(range(end - 24, end - 16))
        g.edges.update(range(end - 8, end))


def axes(axis):
    a = V(axis).normalized()
    b = a.orthogonal().normalized()
    return a, b, a.cross(b).normalized()


def lathe(pos, axis, steps, m, n=16, caps=True):
    # Retain intentional hexagonal fasteners. Resolve the circular
    # silhouette of exposed pipework without subdividing every small screw.
    span = abs(steps[-1][0] - steps[0][0])
    radius = max(r for _, r in steps)
    if n >= 8 and span > 4.5 * radius and radius >= 0.029:
        n = max(n, 24 if radius > 0.053 else 14)
    a, b, c = axes(axis)
    dirs = [b * cos(i * tau / n) + c * sin(i * tau / n) for i in range(n)]
    group = loft([[V(pos) + a * l + dir * r for dir in dirs] for l, r in steps], m, caps)
    if group and n >= 12:
        start = len(group.faces) - (len(steps) - 1) * n
        for i, ((t0, r0), (t1, r1)) in enumerate(zip(steps, steps[1:])):
            band = range(start + n * i, start + n * (i + 1))
            # Keep cap and shoulder normals flat. Smoothing across these
            # faces produces a dark band at a pipe's transition into a nut.
            if abs(r1 - r0) < abs(t1 - t0) * 0.82:
                group.smooth.update(band)
            elif abs(r1 - r0) > 0.002 and abs(t1 - t0) < 0.018:
                group.edges.update(band)


def cyl(x, y, z, r, l, m, axis=(0, 0, 1), n=16, r2=None):
    lathe((x, y, z), axis, [(-l * 0.5, r), (l * 0.5, r2 if r2 else r)], m, n)


def rod(a, b, r, m, n=8):
    v = V(b) - V(a)
    cyl(*((V(a) + V(b)) * 0.5), r, v.length, m, v, n)


def bulb(x, y, z, rx, ry, rz, m, n=10):
    loft(
        [
            [
                (x + rx * cos(i * tau / n) * cos(a), y + ry * sin(i * tau / n) * cos(a), z + rz * sin(a))
                for i in range(n)
            ]
            for a in [-1.47, -0.82, -0.2, 0.45, 1.03, 1.47]
        ],
        m,
    )


def lamp(x, y, z, color, power, r=0.22):
    data = bpy.data.lights.new("Light", "POINT")
    data.energy = power
    data.color = rgb(color)[:3]
    data.shadow_soft_size = r
    obj = bpy.data.objects.new("Light", data)
    obj["owner"] = unit
    scene.collection.objects.link(obj)
    obj.location = (x, y, z)


def sun(pos, power, color):
    data = bpy.data.lights.new("Starlight", "SUN")
    data.energy = power
    data.color = rgb(color)[:3]
    data.angle = 0.16
    obj = bpy.data.objects.new("Sun", data)
    scene.collection.objects.link(obj)
    obj.location = pos
    obj.rotation_euler = (-V(pos)).to_track_quat("-Z", "Y").to_euler()


# Reference survey uses 1672x941 pixels, a 72 m orbit and 72 px per metre
# at the centre. Model coordinates are in metres. No front-facing card or
# camera projection is used on any part of the ship.
sun((-5, 9, 11), 1.34, "c8d8ff")
sun((1, -2, 6), 0.417, "ffd7aa")
X = (1, 0, 0)
Y = (0, 1, 0)
Z = (0, 0, 1)


def local(x, y, a, dx, dy):
    return x + dx * cos(a) - dy * sin(a), y + dx * sin(a) + dy * cos(a)


def chain(points, r, m, n=8):
    # Continuous bends, without the stack of overlapping caps made by
    # separate cylinders. The blend lies inside each segment's turn.
    path = []
    for point in points:
        p = V(point)
        if not path or (p - path[-1]).length > 1e-6:
            path.append(p)
    if len(path) < 2:
        return
    curve = [path[0]]
    for prev, p, nxt in zip(path, path[1:], path[2:]):
        a, b = prev - p, nxt - p
        radius = min(r * 2.24, 0.32 * a.length, 0.32 * b.length)
        a.normalize()
        b.normalize()
        if -0.91 < a.dot(b) < 0.87:
            for k in range(4):
                t = k / 3
                curve.append(p + radius * ((1 - t) ** 2 * a + t * t * b))
        else:
            curve.append(p)
    curve.append(path[-1])
    sides = max(9, n)
    rings = []
    for k, p in enumerate(curve):
        tangent = (curve[min(k + 1, len(curve) - 1)] - curve[max(k - 1, 0)]).normalized()
        if not k or abs(tangent.dot(side)) > 0.97:
            side = tangent.orthogonal().normalized()
        else:
            side = (side - tangent * side.dot(tangent)).normalized()
        up = tangent.cross(side)
        rings.append(
            [p + r * (side * cos(j * tau / sides) + up * sin(j * tau / sides)) for j in range(sides)]
        )
    g = loft(rings, m)
    if g:
        g.smooth.update(range(len(g.faces) - (len(rings) - 1) * sides, len(g.faces)))


def prism(points, z, h, m):
    loft([[(u, v, z + dz) for u, v in points] for dz in [-h / 2, h / 2]], m)


def beam(start, end, w, d, m):
    axis = V(end) - V(start)
    f = V((axis.y, -axis.x, 0)).normalized()
    if f.length < 0.8:
        f = V(X)
    t = axis.normalized().cross(f)
    loft([[V(o) + a * f + b * t for a, b in corners(w, d, 0)] for o in (start, end)], m)


def cutrect(x0, y0, x1, y1, k):
    return [(x + (x0 + x1) / 2, y + (y0 + y1) / 2) for x, y in corners(x1 - x0, y1 - y0, k)]


def area(x, y, z, size, power, color, target, width=None, *, deck_only=False):
    data = bpy.data.lights.new("Fixture", "AREA")
    data.energy = power
    data.color = rgb(color)[:3]
    data.shape = "RECTANGLE"
    data.size = size
    data.size_y = width or size * 0.24
    obj = bpy.data.objects.new("Fixture", data)
    obj["owner"] = unit
    if deck_only:
        obj["deck_only"] = True
    scene.collection.objects.link(obj)
    obj.location = (x, y, z)
    obj.rotation_euler = (V(target) - obj.location).to_track_quat("-Z", "Y").to_euler()


def stripe_box(x, y, z, w, d, h, m=plate):
    box(x, y, z, w, d, h, m, 0.02)
    for k in [-1, 1]:
        box(x + k * w * 0.422, y, z, w * 0.066, d + 0.031, h + 0.031, iron, 0.011)


def bolt(x, y, z, r=0.032):
    cyl(x, y, z, r, 0.019, rib, Z, 6)


def room(x0, y0, x1, y1, k=0.6):
    global part
    part = "Frame"
    x = (x1 + x0) * 0.5
    y = (y1 + y0) * 0.5
    w = x1 - x0
    d = y1 - y0
    outline = cutrect(x0, y0, x1, y1, k)
    prism(outline, -0.348, 0.672, coal)
    box(x, y, -0.64, w - 0.24, d - 0.27, 0.354, heavy, 0.09, cut=k)
    box(x, y, -0.794, w - 0.53, d - 0.61, 0.152, black, 0.034, cut=k)
    # Grooved non-slip transverse deck plates with inset brass latches.
    cols = max(1, round((w - 0.35) / 0.938))
    rows = max(1, round((d - 0.35) / 1.18))
    dx = (w - 0.36) / cols
    dy = (d - 0.36) / rows
    for i in range(cols):
        for j in range(rows):
            xp = x0 + 0.18 + dx * (i + 0.5)
            yp = y0 + 0.18 + dy * (j + 0.5)
            edge = i in (0, cols - 1) and j in (0, rows - 1)
            box(
                xp,
                yp,
                0,
                dx - 0.012,
                dy - 0.014,
                0.055,
                deck if (i + j) % 3 else iron,
                cut=k * 0.31 if edge else 0.033,
            )
            box(xp, yp, 0.032, dx - 0.126, dy - 0.168, 0.011, deck)
            for q in range(11):
                box(xp, yp + (q - 5) * (dy - 0.237) / 11, 0.039, dx - 0.157, 0.015, 0.006, coal)
            if not edge:
                for sign in [-1, 1]:
                    box(xp + sign * 0.17, yp + dy * 0.5 - 0.047, 0.034, 0.086, 0.043, 0.015, brass)
                    box(xp + sign * 0.17, yp + dy * 0.5 - 0.047, 0.046, 0.028, 0.013, 0.009, rubber)
    for ss in (-1, 1):
        for j in range(cols):
            xp = x + (j - (cols - 1) * 0.5) * dx
            box(
                xp,
                y + ss * d * 0.18,
                -0.864,
                dx - 0.055,
                d * 0.3,
                0.118,
                plate if j % 3 else iron,
                0.021,
                cut=0.11,
            )
            box(xp, y + ss * d * 0.18, -0.947, 0.51, 0.542, 0.051, coal, 0.008)
            for q in range(4):
                box(xp + 0.101 * (q - 1.5), y + ss * d * 0.18, -0.985, 0.049, 0.376, 0.036, plate)
        rod(
            (x0 + 0.56, y + ss * (d * 0.5 - 0.652), -0.826),
            (x1 - 0.56, y + ss * (d * 0.5 - 0.652), -0.826),
            0.076,
            brass,
        )
    part = "Roof"
    box(x, y, 2.453, w - 0.07, d - 0.07, 0.166, heavy, 0.034, cut=k)
    for step in range(cols):
        xp = x + (step - (cols - 1) * 0.5) * dx
        length = d - 0.38 - (k * 0.93 if step in (0, cols - 1) else 0)
        box(xp, y, 2.583, dx - 0.022, length, 0.152, iron if step % 2 else plate, 0.026, cut=0.091)
        for ss in (-1, 1):
            box(xp, y + ss * (length * 0.5 - 0.18), 2.665, dx * 0.73, 0.178, 0.028, coal)
            for sign in [-1, 1]:
                bolt(xp + sign * dx * 0.376, y + ss * (length * 0.5 - 0.11), 2.671)
    if w > 2.18 and d > 1.88:
        conduit_bundle(x0 + 0.719, x1 - 0.719, y, max(0.546, d * 0.5 - 0.877))
    if w > 4:
        machinery(x, y)
    part = "Frame"


def wall(start, end, side, high=0.57, top=2.49, window=False, outer=True):
    global part, wall_code
    x, y = start
    u, v = end
    L = math.hypot(x - u, y - v)
    a = math.atan2(v - y, u - x)

    def pt(at, dep, z):
        return (*local(x, y, a, at, dep), z)

    def slab(at, dep, z, w, d, h, m=iron, b=0):
        box(*pt(at, dep, z), w, d, h, m, b, a)

    def line(u, v, d, z, r, m):
        rod(pt(u, d, z), pt(v, d, z), r, m, 16)

    part = "Frame"
    n = max(1, round(L / 1.36))
    step = L / n
    slab(L / 2, 0, (high - 0.592) * 0.5, L + 0.03, 0.32, high + 0.592, black, 0.021)
    for z in [high - 0.071, -0.533]:
        slab(L / 2, -0.023, z, L + 0.021, 0.432, 0.103, iron, 0.016)
    if outer:
        for z, m, r in [(-0.31, iron, 0.071), (-0.129, brass, 0.084), (0.064, coal, 0.104)]:
            line(0.007, L - 0.007, -0.197, z, r, m)
    for j in range(n):
        mid = (j + 0.5) * step
        p = j * step
        slab(mid, 0.004, high, step - 0.016, 0.428, 0.078, plate, 0.012)
        slab(mid, -0.132, high + 0.042, step * 0.631, 0.063, 0.014, iron)
        if outer:
            slab(p, -0.254, -0.006, 0.121, 0.205, 0.935, iron, 0.012)
            slab(p, -0.227, high - 0.07, 0.219, 0.169, 0.231, plate, 0.013)
            slab(p, -0.221, -0.425, 0.232, 0.221, 0.159, heavy, 0.011)
            if (j + 1) % 4 == 0 or step < 0.81:
                slab(mid, -0.25, -0.009, step - 0.097, 0.224, 0.949, heavy, 0.026)
                for k in range(4):
                    slab(mid, -0.368, 0.097 - 0.074 * k, step * 0.48, 0.038, 0.039, coal)
            else:
                for sign in [-1, 1]:
                    beam(
                        pt(mid, -0.342, -0.423),
                        pt(mid + sign * (step * 0.5 - 0.064), -0.342, high - 0.114),
                        0.079,
                        0.102,
                        plate,
                    )
            for dz in [-0.41, high - 0.131]:
                cyl(*pt(p, -0.369, dz), 0.039, 0.048, rib, (sin(a), -cos(a), 0), 6)
            if j % 3 == 0:
                slab(mid, -0.339, -0.421, 0.362, 0.14, 0.146, black, 0.016)
                slab(mid, -0.419, -0.407, 0.258, 0.022, 0.038, amber)
        for dx in [-0.364, 0.364]:
            bolt(*pt(mid + step * dx, 0.129, high + 0.052), 0.026)
    # The lower rail stays in place. The upper section follows the viewing direction.
    part = side
    wall_code = wall_direction(a)
    slab(L * 0.5, 0.014, 0.5 * (high + top), L + 0.029, 0.29, top - high, heavy, 0.016)
    slab(L * 0.5, -0.022, top - 0.221, L + 0.036, 0.399, 0.115, coal, 0.015)
    slab(L * 0.5, 0, top - 0.019, L + 0.063, 0.474, 0.117, heavy, 0.019)
    if unit == 1 and abs(sin(a)) < 0.001:
        # A continuous outer lip covers the narrow spaces between the
        # clamp ends on both straight shoulders. The sockets stay put.
        slab(L * 0.5, -0.2245, top + 0.052, L, 0.052, 0.064, heavy, 0.003)
    for loose in [-0.175, 0.175]:
        slab(L / 2, loose, top + 0.054, L + 0.03, 0.08, 0.073, plate, 0.011)
    for j in range(n):
        mid = (j + 0.5) * step
        p = j * step
        slab(mid, 0.157, 0.5 * (top + high - 0.21), step - 0.069, 0.053, top - high - 0.234, iron, 0.014)
        slab(p, 0.169, 0.5 * (high + top), 0.135, 0.158, top - high, heavy, 0.014)
        slab(p, 0.198, top - 0.177, 0.237, 0.254, 0.445, iron, 0.021)
        slab(p, -0.01, top + 0.06, 0.334, 0.481, 0.153, plate, 0.009)
        slab(p, 0.007, top + 0.147, 0.242, 0.456, 0.034, iron, 0.004)
        slab(mid, 0, top + 0.063, step - 0.261, 0.307, 0.045, black)
        if step > 0.66:
            beam(pt(mid, 0.153, top + 0.112), pt(p + 0.173, -0.144, top + 0.112), 0.053, 0.05, iron)
            beam(pt(mid, 0.153, top + 0.112), pt(p + step - 0.173, -0.14, top + 0.112), 0.053, 0.05, iron)
        for dd in [-0.211, 0.211]:
            slab(mid, dd, top + 0.123, max(0.016, step - 0.238), 0.079, 0.087, plate, 0.008)
        for dd in [0.161, -0.161]:
            bolt(*pt(p, dd, top + 0.177))
        for sign in [-1, 1]:
            beam(
                pt(mid, 0.169, top - 0.091),
                pt(mid + sign * (step / 2 - 0.064), -0.185, top - 0.091),
                0.052,
                0.060,
                iron,
            )
        if window:
            slab(mid, 0.187, 1.728, step - 0.163, 0.09, 0.965, coal, 0.019)
            slab(mid, 0.242, 1.738, step - 0.261, 0.025, 0.829, port, 0.012)
            for dz in [1.292, 2.133]:
                slab(mid, 0.266, dz, step - 0.177, 0.042, 0.045, rib)
            beam(pt(p + 0.035, 0.273, 1.237), pt(p + 0.337, 0.273, 2.239), 0.076, 0.091, iron)
        else:
            slab(mid, 0.193, 1.115, step * 0.701, 0.027, 0.664, heavy)
            for k in range(3):
                slab(mid, 0.217, 1.33 - k * 0.073, step * 0.36, 0.021, 0.026, black)
            if j % 2:
                slab(mid, 0.235, 0.933, 0.241, 0.046, 0.096, brass, 0.013)
        for h in [high + 0.063, top - 0.326]:
            slab(mid, -0.169, h, step - 0.031, 0.167, 0.138, coal, 0.014)
        slab(mid, -0.158, 1.553, step - 0.047, 0.079, 1.444, iron, 0.023)
        if step > 0.79 and high < 1.011:
            coaming(pt, mid, -0.216, step, 1.061, a)
        if outer and step > 0.79 and j % 3 != 1:
            slab(mid, -0.205, 1.612, step - 0.183, 0.119, 0.613, coal, 0.021)
            slab(mid, -0.274, 1.612, step - 0.279, 0.064, 0.463, glass, 0.019)
            slab(mid, -0.312, 1.629, step - 0.334, 0.039, 0.126, amber)
            slab(mid, -0.341, 1.612, 0.053, 0.063, 0.41, iron)
        else:
            for k in range(5):
                slab(mid, -0.216, 1.947 - k * 0.091, step * 0.624, 0.067, 0.038, black)
    wall_code = 0
    part = "Frame"


# The hull wraps around the rooms with raked corners. Stripes are clipped
# to each facet, including the lower return, and are visible from any camera.
def armour(start, end, height, marked=False):
    global part
    part = "Frame"
    x, y = start
    u, v = end
    L = math.hypot(x - u, y - v)
    a = math.atan2(v - y, u - x)

    def pt(s, t, h):
        return (*local(x, y, a, s, -t), h)

    profile = [
        (-0.31, -0.723),
        (0.059, -0.822),
        (0.393, -0.367),
        (0.495, 0.554),
        (0.382, 0.87),
        (0.142, height),
        (-0.196, height - 0.024),
        (-0.286, 0.296),
    ]
    rings = [[pt(side, t, h) for t, h in profile] for side in [0, L]]
    put(
        rings[0] + rings[1],
        [(i, i + 8, (i + 1) % 8 + 8, (i + 1) % 8) for i in range(8)]
        + [tuple(range(8)), tuple(range(15, 7, -1))],
        heavy,
    )

    def clipped(poly, s, sign):
        def side(p):
            return sign * (p[0] - 0.852 * p[1] - s)

        current = []
        for k, p in enumerate(poly):
            q = poly[k - 1]
            v = side(p)
            w = side(q)
            if v * w < 0:
                f = v / (v - w)
                current.append((p[0] + f * (q[0] - p[0]), p[1] + f * (q[1] - p[1])))
            if v >= 0:
                current.append(p)
        return current

    for j in range(1, 5):
        t0, h0 = profile[j]
        t1, h1 = profile[j + 1]

        def facet(s, h):
            return pt(s, t0 + (h - h0) * (t1 - t0) / (h1 - h0) + 0.012, h)

        for k in range(-5, 10):
            left = 0.427 * k
            poly = clipped(
                clipped([(0.017, h0), (L - 0.017, h0), (L - 0.017, h1), (0.017, h1)], left, 1),
                left + 0.427,
                -1,
            )
            if len(poly) > 2:
                put(
                    [facet(*p) for p in poly],
                    [tuple(range(len(poly)))],
                    (paint if k % 2 else stripe) if marked else heavy,
                )
        for ss in [0.084, L - 0.084]:
            for h in (h0 + 0.082, h1 - 0.082):
                cyl(*facet(ss, h), 0.031, 0.04, plate, (sin(a), -cos(a), 0), 6)
    for ss in [0.028, L - 0.028]:
        chain([pt(ss, t + 0.026, h) for t, h in profile[1:6]], 0.025, iron)


def door(x, y, a=0, width=1.102, h=1.82):
    global part
    part = "Frame"

    def pt(xx, d, z):
        return (*local(x, y, a, xx, d), z)

    def piece(xx, d, z, w, depth, height, m, b=0):
        box(*pt(xx, d, z), w, depth, height, m, b, a)

    for sign in [-1, 1]:
        xx = sign * (width * 0.5 + 0.115)
        piece(xx, 0, h * 0.51, 0.263, 0.544, h + 0.027, iron, 0.029)
        piece(xx, -0.302, 1.024, 0.147, 0.101, 1.407, heavy, 0.021)
        piece(xx, -0.361, 0.92, 0.105, 0.029, 0.162, brass, 0.009)
        for k in [0, 1]:
            piece(xx, -0.38, 0.864 + k * 0.097, 0.061, 0.025, 0.039, amber)
        piece(xx, 0, 0.192, 0.342, 0.619, 0.321, coal, 0.029)
        piece(xx, 0, h + 0.053, 0.331, 0.628, 0.406, heavy, 0.037)
        for d in [-0.259, 0.259]:
            chain(
                [
                    pt(sign * width * 0.5, d, 0.035),
                    # Leave the shoulder fillet outside the clear
                    # rectangle, including the asymmetric greenhouse gate.
                    pt(sign * width * 0.5, d, h - 0.131),
                    pt(sign * (width * 0.5 - 0.128), d, h),
                    pt(0, d, h),
                ],
                0.044,
                plate,
            )
            beam(pt(xx, d, h - 0.32), pt(sign * (width * 0.5 - 0.198), d, h + 0.086), 0.116, 0.101, iron)
    piece(0, 0, h + 0.178, width + 0.411, 0.416, 0.343, heavy, 0.028)
    piece(0, -0.011, h + 0.405, width + 0.511, 0.581, 0.097, plate, 0.012)
    piece(0, -0.261, h + 0.083, 0.694, 0.131, 0.103, black, 0.013)
    piece(0, -0.339, h + 0.078, 0.466, 0.026, 0.037, warm)
    piece(0, 0, 0.052, width, 0.577, 0.055, plate)
    lamp(*pt(0, -0.184, h - 0.041), "ff912e", 10, 0.17)


def skirting(x, y, w, d, angle=0):
    for off in [-d / 2, d / 2]:
        box(*local(x, y, angle, 0, off), 0.048, w, 0.039, 0.022, brass, 0.0, angle)
    for j in range(round(w / 0.234)):
        box(
            *local(x, y, angle, -w / 2 + 0.12 + j * 0.234, 0),
            0.047,
            0.141,
            d * 0.783,
            0.015,
            gold,
            0,
            angle + 0.14,
        )


def hatch(x, y, a):
    axis = (sin(a), -cos(a), 0)
    cen = (*local(x, y, a, 0, -0.29), 0.31)
    lathe(
        cen,
        axis,
        [
            (-0.36, 0.83),
            (-0.16, 0.83),
            (-0.13, 0.78),
            (0.09, 0.78),
            (0.14, 0.74),
            (0.19, 0.73),
            (0.19, 0.61),
            (0.1, 0.59),
            (-0.16, 0.57),
        ],
        iron,
        32,
        False,
    )
    for j in range(12):
        theta = j * tau / 12
        dx = 0.716 * cos(theta)
        h = 0.31 + 0.716 * sin(theta)
        cyl(*local(x, y, a, dx, -0.48), h, 0.028, 0.03, rib, axis, 6)
    for depth, r, m in [
        (-0.13, 0.58, rubber),
        (-0.12, 0.53, brass),
        (-0.08, 0.49, coal),
        (-0.05, 0.29, rubber),
    ]:
        cyl(*local(x, y, a, 0, -0.29 - depth), 0.31, r, 0.04, m, axis, 32)
    for side in [-1, 1]:
        box(*local(x, y, a, side * 0.84, -0.18), 0.34, 0.18, 0.39, 1.4, coal, 0.018, a)
        for z in [-0.17, 0.86]:
            box(*local(x, y, a, side * 0.84, -0.28), z, 0.24, 0.49, 0.17, plate, 0.018, a)


def engine(x, y, z, r):
    lathe(
        (x, y, z),
        X,
        [(0, r * 0.87), (0.06, r * 0.94), (0.4, r), (0.9, r * 0.93), (1.3, r * 1.09), (1.56, r * 0.9)],
        coal,
        32,
        False,
    )
    for d, s, m in [
        (0, 0.92, plate),
        (0.12, 0.94, rib),
        (0.28, 0.97, iron),
        (0.6, 1.02, brass),
        (0.78, 1.0, iron),
        (1.2, 1.12, plate),
    ]:
        lathe(
            (x, y, z),
            X,
            [(d - 0.035, r * s * 0.94), (d - 0.028, r * s), (d + 0.02, r * s), (d + 0.04, r * s * 0.97)],
            m,
            32,
            False,
        )
    lathe(
        (x, y, z),
        X,
        [(0.32, 0.43 * r), (0.19, r * 0.61), (0.07, r * 0.68), (-0.01, 0.78 * r), (-0.02, 0.89 * r)],
        iron,
        40,
        False,
    )
    cyl(x + 0.235, y, z, 0.54 * r, 0.046, cold, X, 32)
    for j in range(16):
        q = j * tau / 16
        rod(
            (x + 0.83, y + r * cos(q), z + r * sin(q)),
            (x + 1.5, y + r * cos(q), z + r * sin(q)),
            0.042,
            brass if j % 4 == 1 else plate,
        )
    lamp(x - 0.18, y, z, "6bcfff", 3)


def mug(x, y, z):
    # Turned enamel cup. A true rim, foot ring and glazed inside catch the
    # work light even when viewed almost straight down.
    z += 0.009
    cyl(x, y, z - 0.004, 0.091, 0.012, timber, Z, 28)
    lathe(
        (x, y, z),
        Z,
        [
            (0, 0.052),
            (0.007, 0.059),
            (0.019, 0.067),
            (0.134, 0.07),
            (0.16, 0.074),
            (0.165, 0.073),
            (0.167, 0.069),
            (0.164, 0.066),
            (0.14, 0.064),
            (0.033, 0.06),
            (0.023, 0.048),
        ],
        cup,
        32,
    )
    for height, rad in [(0.015, 0.067), (0.148, 0.073)]:
        lathe(
            (x, y, z + height),
            Z,
            [(-0.002, rad), (0.002, rad), (0.002, rad - 0.002), (-0.002, rad - 0.002)],
            sea,
            32,
            False,
        )
    cyl(x, y, z + 0.129, 0.064, 0.006, timber, Z, 28)
    chain(
        [(x + 0.061 + 0.055 * sin(pi * i / 12), y, z + 0.09 + 0.05 * cos(pi * i / 12)) for i in range(13)],
        0.009,
        cup,
        9,
    )


def knee(a, b, h, m=heavy):
    beam((*a, 0.57), (*b, h), 0.26, 0.233, m)
    beam((*a, 0.714), (*b, h + 0.132), 0.211, 0.058, plate)
    box(*a, 0.61, 0.312, 0.348, 0.268, iron, 0.023)


def worklight(x, y, h, w, color="ffac58", power=16, a=0):
    box(x, y, h + 0.057, w + 0.16, 0.144, 0.121, heavy, 0.017, a)
    box(x, y, h, w, 0.065, 0.037, warm, 0.0, a)
    for sign in [-1, 1]:
        box(*local(x, y, a, sign * (w * 0.5 + 0.026), 0), h, 0.065, 0.124, 0.126, brass, 0.012, a)
    area(x, y, h - 0.042, w, power, color, (*local(x, y, a, 0, -0.59), h - 0.846), 0.089)


def cargo(x, y, z, w=0.648):
    box(x, y, z + w * 0.5, w, w, w, deck, 0.035)
    for ss in [-1, 1]:
        box(x + ss * w * 0.351, y, z + w * 0.5, 0.057, w + 0.024, w + 0.034, coal, 0.016)
    box(x, y - w * 0.53, z + w * 0.54, 0.15, 0.028, 0.126, brass, 0.011)
    box(x, y - w * 0.545, z + w * 0.573, 0.082, 0.021, 0.066, black)


def stool(x, y):
    box(x, y, 0.459, 0.493, 0.46, 0.082, iron, 0.021)
    box(x, y, 0.51, 0.454, 0.432, 0.036, leather, 0.015)
    for i in [-1, 1]:
        for j in [-1, 1]:
            box(x + 0.187 * i, y + 0.176 * j, 0.232, 0.049, 0.049, 0.415, coal, 0.004)
    for i in [-1, 1]:
        box(x, y + 0.177 * i, 0.178, 0.36, 0.037, 0.039, brass)


def dining(x, y, w, d):
    # Four posts, side braces and a separately modelled towel.
    box(x, y, 0.875, w, d, 0.093, plate, 0.019, cut=0.047)
    box(x, y, 0.921, w - 0.093, d - 0.089, 0.012, timber, cut=0.019)
    strip = (d - 0.14) / 5
    for row in range(-2, 3):
        box(x, y + row * strip, 0.936, w - 0.162, strip - 0.005, 0.021, wood if row % 3 else timber, 0.003)
        for side in (-1, 1):
            cyl(x + side * (w * 0.5 - 0.132), y + row * strip, 0.947, 0.011, 0.004, brass, Z, 8)
    for ss in [-1, 1]:
        for tt in [-1, 1]:
            corner = (x + ss * (w * 0.5 - 0.086), y + tt * (d * 0.5 - 0.097))
            box(*corner, 0.436, 0.086, 0.089, 0.801, iron, 0.01)
            box(*corner, 0.081, 0.146, 0.126, 0.079, brass, 0.004)
            bolt(*corner, 0.951, 0.027)
            beam((*corner, 0.549), (x + ss * (w / 2 - 0.313), corner[1], 0.812), 0.044, 0.041, heavy)
        box(x, y + ss * (d * 0.5 - 0.091), 0.791, w - 0.133, 0.076, 0.108, coal)
        box(x + ss * (w * 0.5 - 0.089), y, 0.166, 0.061, d - 0.214, 0.047, plate)


def thermos(x, y, z):
    lathe(
        (x, y, z), Z, [(0, 0.077), (0.03, 0.087), (0.287, 0.082), (0.317, 0.056), (0.394, 0.043)], brass, 16
    )
    for h in [0.033, 0.309, 0.393]:
        cyl(x, y, z + h, 0.081 if h < 0.32 else 0.055, 0.027, iron, Z, 16)
    cyl(x, y, z + 0.425, 0.057, 0.055, foil, Z, 32)
    for k in range(18):
        a = tau * k / 18
        box(x + 0.057 * cos(a), y + 0.057 * sin(a), z + 0.426, 0.004, 0.008, 0.039, coal, 0, a)
    for level in (0.059, 0.235, 0.247):
        cyl(x, y, z + level, 0.088, 0.007, timber, Z, 28)
    box(x, y - 0.082, z + 0.161, 0.115, 0.011, 0.083, heavy, 0.004)
    for j in range(3):
        box(x, y - 0.089, z + 0.144 + 0.017 * j, 0.066 if j else 0.041, 0.005, 0.006, foil)


def cushion(x, y, z, w, d, h, m, k=0.53):
    def signed(v):
        return math.copysign(abs(v) ** k, v)

    layers = []
    for j in range(-4, 5):
        v = j * 0.378
        ring = []
        for i in range(16):
            a = tau * i / 16
            xx = signed(cos(a)) * signed(cos(v))
            yy = signed(sin(a)) * signed(cos(v))
            zz = signed(sin(v))
            ring.append(
                (x + xx * w * 0.5, y + yy * d * 0.5, z + zz * h * 0.5 + 0.006 * sin(xx * 11 + 2 * yy) * zz)
            )
        layers.append(ring)
    group = loft(layers, m)
    if group:
        group.smooth.update(range(len(group.faces) - 128, len(group.faces)))
    # Double welt along the equator of the cushion. Keep the bolster
    # footprint and the hip height used by the crew animation.
    loft([[(xx, yy, z + offset) for xx, yy, _ in layers[4]] for offset in (-0.004, 0.004)], linen, False)


def duvet(x, y, h):
    # The cover rolls over the edge of the lower sheet. Small irregular
    # quilted seams divide the surface without intersecting wooden splats.
    vs = []
    fs = []
    nx = 26
    ny = 12

    def surface(u, v):
        d = abs(v)
        q = 1.0 - max(0.0, (d - 0.74) / 0.26) ** 2
        xx = x - 0.249 + 0.726 * u + 0.012 * cos(v * 7.0)
        yy = y + 0.461 * math.sin(1.426 * v)
        zz = h + 0.192 + 0.13 * q + 0.022 * (1 - u * u)
        zz += 0.01 * cos((u + 0.027 * sin(v * 6)) * pi * 5.0) + 0.009 * cos(v * 11 - u * 0.8)
        zz -= 0.02 * max(0.0, (abs(u) - 0.892) / 0.108)
        return (xx, yy, zz)

    for j in range(ny + 1):
        for i in range(nx + 1):
            vs.append(surface(i * 2 / nx - 1, j * 2 / ny - 1))
            if i < nx and j < ny:
                a = j * (nx + 1) + i
                fs.append((a, a + 1, a + nx + 2, a + nx + 1))
    group = put(vs, fs, blanket)
    if group:
        group.smooth.update(range(len(group.faces) - len(fs), len(group.faces)))
    for edge in [-1, 1]:
        pairs = [surface(edge, j * 2 / ny - 1) for j in range(ny + 1)]
        bottom = [(xx, yy, h + 0.183) for xx, yy, _ in pairs]
        put(pairs + bottom, [(i, i + 1, i + ny + 2, i + ny + 1) for i in range(ny)], bedding)
    for c in [-0.72, 0.69]:
        pairs = [surface(c, j * 2 / ny - 1) for j in range(ny + 1)]
        for k in [-1, 1]:
            chain([(xx + 0.021 * k, yy, zz + 0.006) for xx, yy, zz in pairs], 0.007, leather, 5)
    for c in (-0.928, 0.928):
        pairs = [surface(i * 2 / nx - 1, c) for i in range(nx + 1)]
        chain([(xx, yy, zz + 0.0035) for xx, yy, zz in pairs], 0.004, linen, 6)


def bed(x, y):
    for side in [-1, 1]:
        for sign in [-1, 1]:
            box(x + side * 1.023, y + sign * 0.448, 1.197, 0.104, 0.103, 2.311, iron, 0.014)
            for level in [0.294, 1.223, 2.214]:
                box(x + side * 1.022, y + sign * 0.45, level, 0.137, 0.172, 0.173, brass, 0.009)
    for h in [0.402, 1.286]:
        use(10, -12 if h > 1 else 0)
        box(x, y, h, 2.002, 0.94, 0.14, coal, 0.02)
        box(x, y, h + 0.145, 1.971, 0.887, 0.169, blanket, 0.056)
        cushion(x + 0.724, y, h + 0.266, 0.458, 0.784, 0.248, pillow)
        duvet(x, y, h)
        # Personal bunk rails, lamps and a recessed intercom by the pillow.
        box(x + 0.959, y - 0.014, h + 0.505, 0.032, 0.343, 0.125, coal, 0.007)
        box(x + 0.938, y - 0.035, h + 0.511, 0.011, 0.201, 0.032, warm)
        for side in [-1, 1]:
            box(x + side * 0.969, y - 0.477, h + 0.177, 0.037, 0.077, 0.251, iron, 0.006)
            cyl(x + side * 0.969, y - 0.519, h + 0.212, 0.017, 0.011, brass, Y, 8)
        box(x + 0.703, y - 0.447, h + 0.028, 0.353, 0.063, 0.095, iron, 0.012)
        box(x + 0.695, y - 0.487, h + 0.032, 0.183, 0.026, 0.041, black)
        for i in range(4):
            box(
                x + 0.641 + i * 0.041, y - 0.504, h + 0.032, 0.027, 0.009, 0.019, amber if i == 2 else plate
            )
        rod((x - 0.949, y - 0.461, h - 0.014), (x + 0.933, y - 0.461, h - 0.014), 0.009, brass, 8)
        cushion(x - 0.786, y, h + 0.374, 0.32, 0.85, 0.129, clay, 0.46)
        for k in [-1, 1]:
            box(x - 0.787 + k * 0.12, y - 0.173, h + 0.438, 0.016, 0.427, 0.007, timber)
        rod((x - 0.94, y - 0.488, h + 0.127), (x + 0.176, y - 0.488, h + 0.127), 0.022, brass)
    use(10)
    box(x, y, 2.098, 2.117, 0.86, 0.102, iron, 0.021)
    for k in range(3):
        box(x + (k - 1) * 0.636, y, 0.216, 0.617, 0.842, 0.299, heavy, 0.018)
        box(x + (k - 1) * 0.636, y - 0.439, 0.241, 0.18, 0.047, 0.034, brass)
        box(x + (k - 1) * 0.691, y, 2.259, 0.466, 0.656, 0.188, leather if k % 2 else iron, 0.023)
    worklight(x + 0.199, y - 0.471, 2.233, 0.491, power=8.5)
    lamp(x - 0.126, y - 0.582, 1.063, "f9b163", 3, 0.16)


def drawer(x, y, z, w, d, h, a=0, m=iron):
    def tile(dx, dy, dz, dxs, dys, dzs, mat, b=0.0):
        box(*local(x, y, a, dx, dy), z + dz, dxs, dys, dzs, mat, b, a)

    tile(0, 0, h / 2, w, d, h, coal, 0.016)
    tile(0, -d * 0.5, h * 0.516, w - 0.054, 0.061, h - 0.082, m, 0.018)
    tile(0, -d * 0.54, h * 0.791, w * 0.45, 0.05, 0.054, black, 0.006)
    tile(0, -d * 0.59, h * 0.8, w * 0.293, 0.046, 0.032, brass)
    tile(-w * 0.274, -d * 0.59, 0.156, 0.08, 0.031, 0.035, rib)


def vessel(x, y, z, size, finish):
    lathe(
        (x, y, z),
        Z,
        [
            (0.0, 0.091 * size),
            (0.027 * size, 0.101 * size),
            (0.234 * size, 0.092 * size),
            (0.252 * size, 0.071 * size),
        ],
        finish,
        16,
    )
    cyl(x, y, z + 0.261 * size, 0.092 * size, 0.048 * size, brass, Z, 16)


def hob(x, y, z):
    box(x, y, z, 0.691, 0.71, 0.063, black, 0.019)
    for h in [0.046, 0.064]:
        cyl(x, y, z + h, 0.262, 0.023, coal, Z, 20)
    for j in range(4):
        box(x - 0.272 + j * 0.181, y - 0.387, z - 0.03, 0.061, 0.034, 0.061, brass, 0.01)


def pot(x, y, z, r):
    lathe(
        (x, y, z),
        Z,
        [
            (0, r * 0.74),
            (0.06, r * 0.931),
            (0.205, r),
            (0.227, r * 1.03),
            (0.246, r * 0.986),
            (0.245, r * 0.88),
            (0.143, r * 0.84),
        ],
        foil,
        24,
        False,
    )
    cyl(x, y, z + 0.187, r * 0.917, 0.028, clay, Z, 24)
    for s in [-1, 1]:
        box(x, y + s * r * 1.133, z + 0.146, 0.14, 0.168, 0.056, iron, 0.009)


def kettle(x, y, z):
    lathe(
        (x, y, z),
        Z,
        [(0, 0.134), (0.031, 0.158), (0.146, 0.177), (0.214, 0.127), (0.22, 0.083), (0.241, 0.088)],
        foil,
        24,
    )
    cyl(x, y, z + 0.264, 0.041, 0.045, black)
    chain([(x + 0.126, y, z + 0.131), (x + 0.206, y, z + 0.188), (x + 0.247, y, z + 0.213)], 0.034, plate)
    chain(
        [(x + 0.143 * cos(k * pi / 10), y, z + 0.192 + 0.2 * sin(k * pi / 10)) for k in range(11)],
        0.019,
        black,
    )


def console(x, y, a, w):
    def piece(dx, dy, z, ww, dd, h, m, b=0.0):
        box(*local(x, y, a, dx, dy), z, ww, dd, h, m, b, a)

    piece(0, 0.136, 0.512, w - 0.024, 0.681, 0.96, heavy, 0.029)
    piece(0, 0, 0.95, w, 1.066, 0.107, iron, 0.02)
    piece(0, 0.289, 1.385, w - 0.018, 0.24, 0.776, coal, 0.022)
    piece(0, 0.153, 1.397, w - 0.119, 0.08, 0.625, glass, 0.018)
    piece(0, -0.228, 1.017, w - 0.12, 0.429, 0.041, black)
    for i in range(9):
        for j in range(3):
            piece(
                (i - 4) * w * 0.088,
                -0.366 + j * 0.104,
                1.056,
                0.071,
                0.071,
                0.042,
                plate if rand() < 0.827 else amber,
                0.005,
            )
    for ss in [-1, 1]:
        piece(ss * (w / 2 - 0.063), 0.088, 1.114, 0.035, 0.052, 0.058, amber)
    piece(0, -0.531, 0.993, w - 0.081, 0.028, 0.063, brass)


def drive(x, y, h):
    lathe(
        (x, y, h),
        X,
        [
            (-2.227, 0.329),
            (-1.464, 0.347),
            (-1.381, 0.489),
            (-1.216, 0.496),
            (-1.125, 0.694),
            (-0.846, 0.729),
            (0.986, 0.729),
            (1.066, 0.666),
            (1.158, 0.439),
            (1.32, 0.422),
        ],
        heavy,
        32,
    )
    for off, rad, length, metal in [
        (-2.153, 0.445, 0.125, black),
        (-1.986, 0.394, 0.132, brass),
        (-1.576, 0.436, 0.106, iron),
        (-1.337, 0.623, 0.139, plate),
        (-1.207, 0.606, 0.137, coal),
        (-1.002, 0.795, 0.191, plate),
        (-0.783, 0.81, 0.146, iron),
        (0.578, 0.806, 0.158, plate),
        (0.799, 0.825, 0.116, heavy),
        (1.057, 0.747, 0.12, brass),
        (1.212, 0.56, 0.082, iron),
    ]:
        cyl(x + off, y, h, rad, length, metal, X, 24)
        if rad < 0.58:
            continue
        for j in range(14):
            f = tau * j / 14
            cyl(
                x + off - length * 0.53,
                y + cos(f) * (rad - 0.069),
                h + sin(f) * (rad - 0.069),
                0.041,
                0.076,
                rib,
                X,
                6,
            )
    # The laminated hot core has an open protective cage.
    for j in range(16):
        xx = x - 0.647 + j * 0.076
        cyl(xx, y, h, 0.736, 0.035, coil if j % 4 else brass, X, 28)
    for j in range(12):
        q = j * tau / 12
        r = 0.783
        rod(
            (x - 0.713, y + cos(q) * r, h + sin(q) * r),
            (x + 0.56, y + cos(q) * r, h + sin(q) * r),
            0.039,
            brass if j % 2 else iron,
        )
    for sign in [-1, 1]:
        yy = y + 0.727 * sign
        box(x, yy, 0.156, 2.999, 0.294, 0.253, iron, 0.018)
        for dx in [-1.242, -0.918, 0.757, 1.177]:
            beam((x + dx, yy, 0.284), (x + dx, y + sign * 0.568, 0.746), 0.147, 0.141, plate)
            box(x + dx, yy, 0.312, 0.181, 0.233, 0.138, plate, 0.013)
        rod((x - 1.436, yy + 0.126 * sign, 0.686), (x + 1.377, yy + 0.126 * sign, 0.686), 0.046, brass)
        for dx in [-1.309, 1.311]:
            rod((x + dx, yy, 0.086), (x + dx, yy + 0.126 * sign, 0.874), 0.066, iron)
        lamp(x - 0.096, yy + 0.181 * sign, 1.022, "ff811a", 11, 0.29)
    for r in [0.41, 0.336, 0.228]:
        cyl(x + 1.312 + (0.411 - r) * 0.351, y, h, r, 0.13, brass if r == 0.336 else iron, X, 20)


def leaf(base, tip, across, bow, finish, transform=None):
    # A tapered lamina with a raised central rib. The stream of random
    # numbers is unchanged, so planting positions remain deterministic.
    vertices = [base]
    for t in (0.24, 0.58, 0.823):
        arch = sin(t * pi)
        point = base.lerp(tip, t) + V(Z) * bow * arch
        wing = across * arch
        vertices.extend([point - wing, point + V(Z) * bow * 0.26 * arch, point + wing])
    vertices.append(tip)
    faces = [(0, 1, 2), (0, 2, 3), (7, 10, 8), (8, 10, 9)]
    for i in (1, 2, 4, 5):
        faces.append((i, i + 3, i + 4, i + 1))
    if transform:
        vertices = [transform(*point) for point in vertices]
    group = put(vertices, faces, finish)
    if group:
        group.smooth.update(range(len(group.faces) - len(faces), len(group.faces)))


def sprig(x, y, z, h, count=7, fruit=False):
    for i in range(count):
        a = tau * (i / count + rand() * 0.112)
        r = h * (0.295 + 0.247 * rand())
        v = V((cos(a) * r, sin(a) * r, h * (0.423 + 0.621 * rand())))
        base = V((x, y, z))
        n = V((-sin(a), cos(a), 0)) * h * (0.076 + 0.113 * rand())
        leaf(base, base + v, n, 0.219 * h, rng.choice(greens))
    if fruit:
        for j in range(2):
            bulb(
                x + (0.099 * rand() - 0.04),
                y - rand() * 0.104,
                z + h * (0.54 + rand() * 0.22),
                0.047,
                0.046,
                0.049,
                red if j == 1 else paint,
                6,
            )


def tray(x, y, z, w, d, h, rows):
    box(x, y, z, w, d, 0.243, iron, 0.027)
    box(x, y, z + 0.083, w + 0.039, d + 0.035, 0.06, plate, 0.009)
    box(x, y, z + 0.136, w - 0.055, d - 0.073, 0.047, leather, 0.011)
    # Irrigation tube with individual emitters and an inset humidity readout.
    yy = y - d / 2 - 0.026
    rod((x - w * 0.48, yy, z + 0.04), (x + w * 0.48, yy, z + 0.04), 0.013, heavy, 9)
    for i in (-1, 0, 1):
        cyl(x + w * 0.36 * i, yy, z + 0.04, 0.021, 0.031, brass, X, 8)
    box(x + w * 0.24, yy, z - 0.033, 0.233, 0.032, 0.086, coal, 0.005)
    for i in range(5):
        box(
            x + w * 0.24 + (i - 2) * 0.035,
            yy - 0.019,
            z - 0.03,
            0.024,
            0.011,
            0.031,
            sea if i > 1 else blue,
        )
    for k in range(rows):
        for i in range(round(w / 0.211)):
            xx = x - w * 0.5 + 0.114 + i * (w - 0.191) / max(1, round(w / 0.211) - 1)
            yy = y + ((k + 0.5) / rows - 0.5) * (d - 0.115)
            sprig(xx, yy, z + 0.153, h * (0.658 + rand() * 0.547), 9, rand() > 0.716)


def greenhouse(x, y, z, width):
    for sign in [-1, 1]:
        for side in [-1, 1]:
            xx = x + sign * (width * 0.5 + 0.036)
            rod((xx, y + side * 0.349, 0.046), (xx, y + side * 0.349, z + 0.098), 0.032, iron)
        beam((xx, y - 0.39, z - 0.027), (xx, y + 0.39, z - 0.027), 0.068, 0.085, plate)
    for h in [0.396, z * 0.512]:
        tray(x, y, h, width, 0.716, 0.381, 2)
        box(x, y + 0.37, h + 0.173, width + 0.16, 0.083, 0.065, plate)
        box(x, y - 0.4, h - 0.068, width + 0.16, 0.062, 0.043, brass)
    for h in [z, z * 0.512 - 0.147]:
        box(x, y, h, width + 0.156, 0.241, 0.091, coal, 0.012)
        box(x, y, h - 0.059, width - 0.021, 0.198, 0.027, leaflight)
        area(x, y, h - 0.082, width * 0.91, 28, "ffdf88", (x, y - 0.068, h - 0.456), 0.175)
    for h in [0.21, 0.658]:
        rod((x - width * 0.5 - 0.06, y - 0.419, h), (x + width * 0.5 + 0.06, y - 0.419, h), 0.029, iron)


def guard(p, q, r, s, bias=0.0, back=0.218, colors=True, outward=None):
    a, b, c, d = map(V, (p, q, r, s))
    n = (b - a).cross(d - a).normalized()
    if n.dot(V(outward or (-0.465, -0.761, 0.455))) < 0:
        a, b, c, d = b, a, d, c
        n = -n

    def xyz(u, v, z=0):
        return a * (1 - u) * (1 - v) + b * u * (1 - v) + c * u * v + d * (1 - u) * v + n * z

    face = [a, b, c, d]
    put(
        face + [v - back * n for v in face],
        [(0, 1, 2, 3), (7, 6, 5, 4)] + [(i, 4 + i, 4 + (i + 1) % 4, (i + 1) % 4) for i in range(4)],
        heavy,
    )

    def clip(poly, t, sign):
        dst = []
        for i, here_ in enumerate(poly):
            prior = poly[i - 1]

            def val(uv):
                return sign * (uv[0] + bias * uv[1] - t)

            w = val(prior)
            k = val(here_)
            if w * k < 0:
                f = w / (w - k)
                dst.append((prior[0] + (here_[0] - prior[0]) * f, prior[1] + (here_[1] - prior[1]) * f))
            if k >= 0:
                dst.append(here_)
        return dst

    for i in range(-6, 10):
        t = i * 0.231 + 0.046
        strip = clip(
            clip([(0.012, 0.018), (0.988, 0.018), (0.988, 0.982), (0.012, 0.982)], t, 1), t + 0.231, -1
        )
        if len(strip) > 2:
            put(
                [xyz(u, v, 0.011) for u, v in strip],
                [tuple(range(len(strip)))],
                (paint if i % 2 == 0 else stripe) if colors else iron,
            )
    for u in [0.04, 0.959]:
        for v in [0.067, 0.479, 0.934]:
            if n.length > 0.9:
                cyl(*xyz(u, v, 0.018), 0.026, 0.032, rib, n, 6)
    for k in range(61):
        u = rand() * 0.938 + 0.031
        v = rand() * 0.932 + 0.031
        w = rand() ** 2 * 0.018 + 0.002
        h = rand() ** 2 * 0.018 + 0.003
        put(
            [
                xyz(u - i * w, v + j * h, 0.014)
                for i, j in [(-1.0, -0.37), (-0.16, 1), (0.68, 0.65), (1, -0.113), (0.143, -0.89)]
            ],
            [(0, 1, 2, 3, 4)],
            rng.choice([coal, iron, brass, heavy]),
        )


def inset(a, b, c, d, thickness, m):
    pts = list(map(V, [a, b, c, d]))
    n = (pts[1] - pts[0]).cross(pts[3] - pts[0]).normalized()
    put(
        pts + [v - n * thickness for v in pts],
        [(0, 1, 2, 3), (7, 6, 5, 4)] + [(i, i + 4, (i + 1) % 4 + 4, (i + 1) % 4) for i in range(4)],
        m,
    )


recipe("furniture.py")
recipe("hull_parts.py")
recipe("refit.py")
if extension:
    recipe("rooms.py")
    recipe("expansion.py")
else:
    recipe("layout.py")
    recipe("core.py")
    use()
    recipe("fittings.py")
write_furnishings(out)
recipe("export.py")
