"""Real-time edge loops for Keel 01, rebuilt from the same dimensions as the workshop model."""

from math import acos, ceil, pi

from geometry import Kit, ZERO, Z, circle, sides
from mathutils import Vector


def radial_steps(count, radius, allowance):
    """Subdivide a quarter turn from the maximum chord error, keeping authored flats."""
    if count <= 8 or radius <= 0:
        return count
    angle = acos(max(-1.0, 1.0 - allowance / radius))
    steps = 4 * ceil(pi / (4 * angle))
    return min(count, max(8, steps))


class FlightKit(Kit):
    """Keep the sealing surfaces and broad highlights. Replace tiny compound fillets in the bake."""

    def mesh(self, vertices, faces, mat, bevel=0, smooth=False, segments=2):
        if self.current != "Gauge" and bevel:
            if bevel <= 0.0055:
                bevel = 0
            elif bevel < 0.016:
                segments = 1
        super().mesh(vertices, faces, mat, bevel, smooth, segments)

    def cyl(self, pos, radius, length, mat, axis=Z, n=24, bevel=0, r2=None):
        outer = max(radius, r2 or 0)
        # Below sixteen sides the longitudinal edges hit Blender's bevel
        # threshold and make collapsed slivers on the seat's throttle rollers.
        if self.current != "Gauge" and bevel <= 0.0055:
            n = radial_steps(n, outer, 0.0016)
        super().cyl(pos, radius, length, mat, axis=axis, n=n, bevel=bevel, r2=r2)

    def lathe(self, pos, axis, profile, mat, n=48, closed=False):
        rows = list(profile)
        radius = max(r for _, r in rows)
        # Retain the measured bore, cone outlet and engine spigot. No generic decimation
        # may move the contact planes or the vertices used for alignment.
        if not self.current.startswith(("Hatch", "Gauge")):
            fit = self.current.startswith("Engine") and radius >= 0.24
            n = radial_steps(n, radius, 0.0005 if fit else 0.002)
        super().lathe(pos, axis, rows, mat, n=n, closed=closed)

    def ring(self, pos, major, minor, mat, axis=Z, n=40, m=8):
        if self.current != "Gauge":
            n = radial_steps(n, major + minor, 0.0015)
            m = min(m, 6 if minor > 0.006 else 4)
        super().ring(pos, major, minor, mat, axis=axis, n=n, m=m)

    def ball(self, pos, radii, mat, n=20, rings=12, rot=ZERO):
        count = radial_steps(n, max(radii), 0.002)
        super().ball(pos, radii, mat, n=count, rings=min(rings, max(6, count // 2)), rot=rot)

    def pipe(self, points, radius, mat, n=10):
        # Maintain tube joins and their centreline. Thin cable bundles are smooth shaded.
        if self.current != "Gauge" and radius < 0.016:
            n = min(n, 7)
        path = [Vector(p) for p in points]
        if len(path) > 3 and (path[0] - path[-1]).length < 1e-6:
            # A closed gasket has one loop at the joint, not two overlapping pipe ends.
            path.pop()
            centre = sum(path, Vector()) / len(path)
            points = []
            for i, c in enumerate(path):
                tangent = (path[(i + 1) % len(path)] - path[i - 1]).normalized()
                across = tangent.cross(c - centre).normalized()
                outward = across.cross(tangent)
                if outward.length < 0.99:
                    raise ValueError("Singular closed gasket")
                points.extend(c + radius * (a * outward + b * across) for a, b in circle(n))
            self.mesh(points, list(sides(n, len(path), closed=True)), mat, smooth=True)
        else:
            super().pipe(path, radius, mat, n=n)

    def finish_geometry(self):
        super().finish_geometry()
        import bmesh
        import bpy

        for obj in bpy.context.scene.objects:
            if obj.type != "MESH" or not obj.get("label"):
                continue
            # Tiny slivers where a curve closes can collapse in the packed vertex grid.
            # Weld only contours of an individual engraved glyph, before joining panels.
            mesh = bmesh.new()
            try:
                mesh.from_mesh(obj.data)
                bmesh.ops.dissolve_degenerate(mesh, edges=list(mesh.edges), dist=0.00015)
                mesh.to_mesh(obj.data)
            finally:
                mesh.free()
            obj.data.update()

    @staticmethod
    def trim(groups):
        from overlaps import seat_panels
        from buried import remove_buried

        for key, obj in groups.items():
            if key not in ("Gauge", "Glass"):
                saved = remove_buried(obj)
                offset = 0.00085 if key in {"StarboardWall", "PortWall"} else 0.00048
                moved = seat_panels(obj, offset=offset, recess=key.startswith("Hatch"))
                print("Trim", key, "buried", saved, "recessed", *moved, flush=True)
        if "Eva" in groups:
            _suit_seams(groups["Eva"].data)


def _suit_seams(mesh):
    """Unwrap each bend of the wound line and split the sharp fabric pleats."""
    previous = {}
    for face in mesh.polygons:
        stock = mesh.materials[face.material_index].name
        if stock not in {"tie", "pressure"}:
            continue
        for index in face.loop_indices:
            number = mesh.loops[index].edge_index
            edge = mesh.edges[number]
            if stock == "tie":
                a, b = (mesh.vertices[v].co for v in edge.vertices)
                # The five-sided 28 mm cord winds round an 18-sided drum.
                # Only the cross-sections are shorter than the drum pitch.
                if (a - b).length < 0.03:
                    edge.use_seam = True
            elif number in previous and face.normal.dot(previous[number]) < 0.98:
                edge.use_seam = True
            previous[number] = face.normal.copy()
