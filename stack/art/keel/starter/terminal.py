"""Standalone offline build for the fixed sections of Orbital Terminal 01.

Run Blender in background mode with -P terminal.py -- --out <scratch>.
Use --preview to include the unmodified tug for alignment, --check for
the mechanical fit alone. The moving umbilical belongs to the flight rig.
"""

import argparse
import json
from math import cos, sin, tau
from pathlib import Path
import sys
import struct
import subprocess

import bpy
from mathutils.bvhtree import BVHTree

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))


def build():
    import terminal_concourse as gate
    import terminal_wings
    from geometry import Kit
    from materials import Palette
    from terminal_parts import install
    from terminal_retopo import refine

    bpy.ops.wm.read_factory_settings(use_empty=True)
    k = Kit(Palette(detail=False))
    install(k)
    gate.build(k)
    terminal_wings.build(k)
    k.finish_geometry()
    refine()
    return k


def check(out, packed=False):
    import terminal_ports as gate
    from mesh_check import check_lightmap, check_triangles

    # A 96-sided flange has 0.72 mm chord error. The packed 44 m mesh
    # adds at most 0.48 mm radial error from its 16-bit position grid.
    radial_tolerance = 0.00121 if packed else 0.001
    verts, faces = [], []
    tally = {}
    objects = [ob for ob in bpy.context.scene.objects if ob.type == "MESH"]
    for ob in objects:
        m = ob.data
        base = len(verts)
        verts.extend(ob.matrix_world @ v.co for v in m.vertices)
        faces.extend(tuple(base + i for i in p.vertices) for p in m.polygons)
        m.calc_loop_triangles()
        if packed:
            check_triangles(m)
        name = ob.get("assembly") or ob.parent["assembly"]
        tally[name] = tally.get(name, 0) + len(m.loop_triangles)

    if packed:
        check_lightmap([ob.data for ob in objects])
    assert set(tally) == {"G01_Concourse", "G01_Aft", "G01_Tower"}
    assert not any(v.x > gate.FACE + 0.0001 and v.y >= -9.85 for v in verts)
    assert all(v.x <= -4.7 for v in verts)
    tree = BVHTree.FromPolygons(verts, faces)
    covers, bores, flanges = [], [], []
    for y, z in ((0, gate.AXIS), *gate.FREIGHT):
        # The permanent cargo shelf and its lights stay below an approaching flange.
        assert all(
            (v.y - y) ** 2 + (v.z - z) ** 2 > gate.FLANGE**2 for v in verts if v.x > gate.FACE + 0.0001
        )
        for i in range(192):
            # Offset the rays from the exact polygon vertices shared by adjacent faces.
            t = tau * (i + 0.197) / 192
            u, v = cos(t), sin(t)
            hit = tree.ray_cast((gate.FACE - 0.039, y, z), (0, u, v), 1.6)[3]
            assert hit is not None and abs(hit - gate.BORE) < radial_tolerance
            outside = tree.ray_cast((gate.FACE - 0.039, y + 1.4 * u, z + 1.4 * v), (0, -u, -v), 0.1)[3]
            assert outside is not None and abs(1.4 - outside - gate.FLANGE) < radial_tolerance, (
                y,
                z,
                i,
                outside,
            )
            bores.append(hit)
            flanges.append(1.4 - outside)
            assert tree.ray_cast((gate.FACE + 0.001, y + 1.339 * u, z + 1.339 * v), (1, 0, 0), 4)[0] is None
            for radius in (0, 0.34, 0.85, 1.039):
                hit = tree.ray_cast((gate.FACE, y + radius * u, z + radius * v), (-1, 0, 0), 1.3)[3]
                assert hit is not None and 0.78 < hit < 1.1, (y, z, radius, hit)
        covers.append(tree.ray_cast((gate.FACE, y, z), (-1, 0, 0), 1.3)[3])
    assert all(abs(d - 0.877) < 0.001 for d in covers)
    stats = {
        "triangles": sum(tally.values()),
        "vertices": len(verts),
        "boreRadius": [min(bores), max(bores)],
        "flangeRadius": [min(flanges), max(flanges)],
        "sections": tally,
        "bore": 2 * gate.BORE,
        "flange": 2 * gate.FLANGE,
        "depth": covers[0],
        "closed": len(covers),
        "bounds": [[min(a), max(a)] for a in zip(*verts)],
    }
    print("Terminal", stats, flush=True)
    if stats["triangles"] > 80_000:
        raise ValueError("The fixed terminal went over its budget")
    name = "terminal-packed.json" if packed else "terminal.json"
    (out / name).write_text(json.dumps(stats, indent=2))
    return stats["triangles"]


def preview(k, args):
    import cabin
    import drives
    import photography as lens
    import quarters
    import shell
    from terminal_finish import clad

    clad(k)
    for part in (shell, drives, cabin, quarters):
        part.build(k)
    k.finish_geometry()
    lens.SHOTS["orbit"] = lens.Shot((28.89, -18.28, 17.89), (0, -0.605, 0.671), 31.4, 1.756)
    clear = ("StarboardWall", "DoorR", "HatchR", "Cryo", "Eva")
    lens.SHOTS["lock"] = lens.Shot((28.89, -18.28, 17.89), (0, -0.605, 0.671), 20.3, 1.756, clear=clear)
    lens.SHOTS["detail"] = lens.Shot((0.28, -7.806, 4.287), (-8.011, -2.529, 1.331), 8.315, 1.54, clear=clear)
    lens.SHOTS["crown"] = lens.Shot((-0.14, -5.961, 12.199), (-14.42, 4.108, 6.825), 15.39, 1.52)
    lens.SHOTS["terminal"] = lens.Shot((39, -25, 23), (-12, -0.15, -1), 49.05, 1.47)
    lens.SHOTS["freight"] = lens.Shot((12, -13.77, 2.542), (-7.435, -14.006, -1.254), 15.943, 2.02)
    lens.SHOTS["freight_angle"] = lens.Shot((3.849, -20.973, 3.241), (-7.519, -14.962, -1.244), 15.621, 1.78)
    args.cpu = True
    args.draft = True
    args.part = "terminal"
    args.blend = False
    scene = bpy.context.scene
    scene.cycles.device = "CPU"
    lens.configure(scene, args)
    lens.light_rig(scene)
    lens.area("Concourse fill", (4, -15, 7), (-10, -5, 0), 10, 13, "a2c5d2", 1890)
    lens.area("Daybreak", (-6, 14, 16), (-11, -1, 1), 4, 11, "d0e8ee", 6400)
    lens.area("Horizon", (-21, 12, 8), (-13, 2, 1), 3, 22, "87b4c5", 4450)
    lens.area("Port lamp", (-6.241, 0, 2.957), (-8.231, -1.58, 1.173), 0.58, 0.172, "ffba6d", 38)
    if args.view.startswith("freight"):
        lens.area("Freight inspection", (-1, -17, 1.3), (-7.4, -14, -1.39), 13, 3.2, "d8e6ee", 1360)
    lens.optics(scene)
    for name in args.view.split(","):
        lens.set_camera(scene, name, args.width)
        scene.render.filepath = str(args.out / f"{name}.png")
        bpy.ops.render.render(write_still=True)


def verify_materials(path):
    """Both raw and compressed assets must retain the named alloy on COLOR_0."""
    with path.open("rb") as stream:
        magic, version, size, count, tag = struct.unpack("<4sIII4s", stream.read(20))
        assert magic == b"glTF" and version == 2 and tag == b"JSON" and size == path.stat().st_size
        data = json.loads(stream.read(count))
    parts = [p for mesh in data["meshes"] for p in mesh["primitives"]]
    if len(parts) > 13 or len(data["meshes"]) != 3:
        raise ValueError("Terminal batching changed")
    metals = 0
    for part in parts:
        mat = data["materials"][part["material"]]
        if mat.get("extras", {}).get("finish") != "metal" or "emissiveFactor" in mat:
            continue
        attrs = part["attributes"]
        if "COLOR_0" not in attrs or "COLOR_1" in attrs:
            raise ValueError("The alloy was not exported as the primary vertex colour")
        assert "TEXCOORD_0" in attrs and "TEXCOORD_1" in attrs
        assert mat["occlusionTexture"]["texCoord"] == 1
        assert mat["normalTexture"].get("texCoord", 0) == 0 and "TANGENT" in attrs
        pbr = mat["pbrMetallicRoughness"]
        assert "baseColorTexture" in pbr and "metallicRoughnessTexture" in pbr
        metals += 1
    if metals != 6:
        raise ValueError("Each section must retain its two metal finishes")
    print("Verified", path.name, len(parts), "primitives", metals, "coated metal surfaces")


def round_trip(path, triangles, packed=False):
    verify_materials(path)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(path), merge_vertices=False)
    if check(path.parent, packed=packed) != triangles:
        raise ValueError(f"Triangle count changed in {path.name}")


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--check", action="store_true")
    cli.add_argument("--preview", action="store_true")
    cli.add_argument("--gltfpack", type=Path, help="Optional path to gltfpack 0.25 for the flight model")
    cli.add_argument("--width", type=int, default=800)
    cli.add_argument("--view", default="orbit,lock,terminal")
    cli.add_argument("--samples", type=int, default=4)
    args = cli.parse_args(sys.argv[sys.argv.index("--") + 1 :])
    args.out.mkdir(exist_ok=True, parents=True)
    k = build()
    triangles = check(args.out)
    if args.check:
        return
    if args.preview:
        preview(k, args)
    else:
        from terminal_finish import export

        export(k, args.out)
        source = args.out / "terminal.glb"
        round_trip(source, triangles)
        if args.gltfpack:
            packed = args.out / "terminal-retopo.glb"
            subprocess.run(
                [
                    str(args.gltfpack),
                    "-i",
                    str(source),
                    "-o",
                    str(packed),
                    "-cc",
                    "-kn",
                    "-km",
                    "-ke",
                    "-kv",
                    "-vp",
                    "16",
                    "-vt",
                    "16",
                    "-vtf",
                    "-vn",
                    "12",
                    "-vc",
                    "8",
                ],
                check=True,
            )
            round_trip(packed, triangles, packed=True)


if __name__ == "__main__":
    main()
