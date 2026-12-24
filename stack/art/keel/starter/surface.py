"""Metric coordinates for the rolled sheet, fabric and machined components."""

import bpy
import numpy as np
from pathlib import Path

MODELS = Path(__file__).resolve().parents[4] / "src/slices/directions/ship/flight/ui/web/assets/models"


def vectors(items, prop, size=3, dtype="f"):
    data = np.empty((len(items), size), dtype=dtype)
    items.foreach_get(prop, data.ravel())
    return data


def _folds(mesh, normals, planes):
    # Wrinkled fabric can have a pair of triangles facing opposite ways on
    # the dominant plane. Pick the strongest shared axis of the actual split.
    mesh.calc_loop_triangles()
    owners = vectors(mesh.loop_triangles, "polygon_index", 1, "i").ravel()
    tri = vectors(mesh.loop_triangles, "normal")
    selected = planes[owners]
    alignment = tri[np.arange(len(tri)), selected] * normals[owners, selected]
    for i in np.unique(owners[alignment <= 0]):
        candidates = tri[owners == i] * np.sign(normals[i])
        scores = np.min(candidates, axis=0)
        if scores.max() > 0:
            planes[i] = np.argmax(scores)


def sheet(mesh):
    # Project each face onto its dominant plane at a constant 1.10 m per tile.
    # Orientation follows the forming direction. Opposite sides read the same way.
    # Converted text can bring an empty UVMap into its whole assembly.
    # Install the physical sheet as TEXCOORD_0 before unwrapping the shadows.
    for old in list(mesh.uv_layers):
        mesh.uv_layers.remove(old)
    normals = vectors(mesh.polygons, "normal")
    planes = np.argmax(np.abs(normals), axis=1)
    _folds(mesh, normals, planes)
    axes = np.array([(1, 2), (0, 2), (0, 1)], dtype="i")[planes]
    side = normals[np.arange(len(planes)), planes] * np.where(planes == 1, -1, 1)
    counts = vectors(mesh.polygons, "loop_total", 1, "i").ravel()
    loops = vectors(mesh.loops, "vertex_index", 1, "i").ravel()
    corners = vectors(mesh.vertices, "co")[loops]
    uv = np.take_along_axis(corners, np.repeat(axes, counts, axis=0), axis=1) / 1.1
    uv[:, 0] *= np.repeat(np.where(side < 0, -1, 1), counts)
    layer = mesh.uv_layers.new(name="Sheet", do_init=False)
    layer.uv.foreach_set("vector", uv.ravel())
    mesh.uv_layers.active = layer


def feed(tree, place):
    """RG is tangent normal XY, B is roughness, A stores mill marks."""
    roll = place("TexImage", -1230, -750)
    roll.image = bpy.data.images.load(str(MODELS / "patina.png"), check_existing=True)
    roll.image.colorspace_settings.name = "Non-Color"
    roll.image.alpha_mode = "CHANNEL_PACKED"
    split = place("SeparateColor", -937, -790)
    tree.links.new(roll.outputs[0], split.inputs[0])
    normal = place("CombineColor", -713, -903)
    tree.links.new(split.outputs[0], normal.inputs[0])
    tree.links.new(split.outputs[1], normal.inputs[1])
    normal.inputs[2].default_value = 1
    bump = place("NormalMap", -456, -862)
    bump.inputs["Strength"].default_value = 0.84
    tree.links.new(normal.outputs[0], bump.inputs["Color"])
    return (bump.outputs[0], split.outputs[2], roll.outputs["Alpha"])
