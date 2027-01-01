"""Make a portable source scene with named, removable mechanical assemblies."""

from pathlib import Path
import bpy
from mathutils import Vector

CATEGORIES = {
    "01 · Pressure shell": "Hull Floor Bow Glass AftWall PortWall StarboardWall",
    "02 · Removable lid": "Roof",
    "03 · Docking": "HatchL DoorL HatchR DoorR HatchAft DoorAft",
    "04 · Propulsion": "EngineL EngineR",
    "05 · Equipment": "Seat Helm Service Cryo Eva Bunk Nook Table",
    "06 · Portable stores": "Emergency Cargo RawSupplies Keepsakes",
    "07 · Inspection": "Gauge",
    "08 · Stage": "Plume Sky Studio",
}


def organise(scene):
    parents = {}
    for title, names in CATEGORIES.items():
        collection = bpy.data.collections.new(title)
        scene.collection.children.link(collection)
        for name in names.split():
            child = bpy.data.collections.new(name)
            collection.children.link(child)
            parents[name] = child
    for ob in list(scene.objects):
        name = ob.get("assembly", "Studio")
        for coll in list(ob.users_collection):
            coll.objects.unlink(ob)
        parents[name].objects.link(ob)
        if ob.type == "MESH" and name not in {"Plume", "Sky"}:
            ob.data.name = ob.name
    bpy.context.view_layer.update()
    bpy.ops.object.select_all(action="DESELECT")
    for ob in scene.objects:
        ob.hide_set(ob.hide_render or ob.type != "MESH" or ob.get("assembly") in {"Plume", "Sky"})


def lay_out(tree):
    # Arrange nodes by longest path to the output. No overlapping texture nodes.
    depths = {}

    def visit(node, depth):
        if depth <= depths.get(node, -1):
            return
        depths[node] = depth
        for socket in node.inputs:
            for edge in socket.links:
                visit(edge.from_node, depth + 1)

    for node in tree.nodes:
        if not node.outputs:
            visit(node, 0)
    positions = {}
    for node, depth in depths.items():
        y = positions.get(depth, 200.0)
        node.location = (340.0 - depth * 350.0, y)
        positions[depth] = y - 230.0 - len(node.inputs) * 35.0 - (320.0 if node.type.startswith("TEX") else 0.0)


def edit_view(scene):
    for area in bpy.context.screen.areas:
        if area.type != "VIEW_3D":
            continue
        space = area.spaces.active
        space.overlay.show_overlays = False
        space.shading.color_type = "MATERIAL"
        space.shading.light = "STUDIO"
        space.shading.show_cavity = True
        space.shading.cavity_type = "WORLD"
        space.shading.show_specular_highlight = True
        space.shading.background_type = "WORLD"
        view = space.region_3d
        view.view_perspective = "ORTHO"
        view.view_location = Vector((0.0, -0.6, 0.8))
        view.view_rotation = scene.camera.rotation_euler.to_quaternion()
        view.view_distance = 13.0


def save(scene, directory: Path):
    organise(scene)
    edit_view(scene)
    for mat in bpy.data.materials:
        if mat.node_tree:
            lay_out(mat.node_tree)
    lay_out(scene.world.node_tree)
    lay_out(scene.compositing_node_group)
    scene.unit_settings.system = "METRIC"
    scene.render.filepath = "//Keel-01-"
    scene.render.use_persistent_data = False
    scene.world.color = (0.01, 0.02, 0.043)
    bpy.ops.file.pack_all()
    for image in bpy.data.images:
        if image.packed_file:
            image.filepath_raw = "//maps/" + Path(image.filepath_raw).name
    bpy.ops.wm.save_as_mainfile(filepath=str(directory / "Keel-01.blend"), compress=True)
