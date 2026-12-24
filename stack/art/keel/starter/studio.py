"""Build, inspect and render the approval model of pilot cabin 01."""

import argparse
from collections import Counter
from pathlib import Path
import importlib
import json
import sys
import bpy

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))


def build(parts, detail, *, retopo=False):
    from geometry import Kit
    from materials import Palette

    bpy.ops.wm.read_factory_settings(use_empty=True)
    if retopo:
        from retopology import FlightKit

        k = FlightKit(Palette(detail))
    else:
        k = Kit(Palette(detail))
    for part in parts:
        importlib.import_module(part).build(k)
    k.finish_geometry()
    if detail:
        from surface import sheet

        for part in bpy.context.scene.objects:
            if part.type == "MESH":
                sheet(part.data)
    return k


def measure(out):
    tally = Counter()
    for o in bpy.context.scene.objects:
        if o.type == "MESH":
            o.data.calc_loop_triangles()
            tally[o["assembly"]] += len(o.data.loop_triangles)
    print("01 triangles:", sum(tally.values()), dict(tally), flush=True)
    (out / "triangles.json").write_text(json.dumps(tally, indent=2))


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--part", choices=["cabin", "shell", "drives"])
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--check", action="store_true")
    cli.add_argument("--draft", action="store_true")
    cli.add_argument("--cpu", action="store_true")
    cli.add_argument("--blend", action="store_true")
    cli.add_argument("--web", action="store_true")
    cli.add_argument("--retopo", action="store_true", help="Build the real-time topology from the approved surfaces")
    cli.add_argument("--packed", action="store_true", help="Inspect the final .web.glb including its lightmap")
    cli.add_argument("--inspect", action="store_true", help="Read back the two exported GLBs")
    cli.add_argument("--usdz", action="store_true", help="Export a closed Apple model after readback")
    cli.add_argument("--rays", type=int, default=24)
    cli.add_argument("--view", default="closed")
    cli.add_argument("--width", type=int, default=800)
    cli.add_argument("--samples", type=int, default=8)
    args = cli.parse_args(sys.argv[sys.argv.index("--") + 1 :])
    args.out = args.out.resolve()
    args.out.mkdir(exist_ok=True, parents=True)
    if args.inspect or args.usdz or args.packed:
        from realtime import inspect

        inspect(args.out, args.usdz, args.packed)
        return
    parts = [args.part] if args.part else ["shell", "drives", "cabin", "quarters"]
    if not args.part and (args.check or args.web or args.blend or "dock" in args.view):
        parts.append("drives_gauge")
    if args.retopo and args.web and args.rays:
        from detail_bake import reference

        build(parts, False)
        reference(args.out)
    k = build(parts, not (args.draft or args.check or args.web), retopo=args.retopo)
    groups = None
    if args.retopo:
        import realtime

        groups = realtime.assemblies(bpy.context.scene)
        k.trim(groups)
    measure(args.out)
    if not args.part and "drives_gauge" in parts:
        from flightcheck import verify

        checks = verify()
        (args.out / "inspection.json").write_text(json.dumps(checks, indent=2, allow_nan=False))
        print("Verified datums, passages and mirror symmetry", checks["passage_lengths"], flush=True)
    if args.check:
        return
    if args.web:
        from realtime import export

        export(k, args, groups)
        return
    from photography import shoot

    shoot(args)


if __name__ == "__main__":
    main()
