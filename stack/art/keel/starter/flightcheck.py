"""Measure the assembled 01 in Blender world space, in metres, before export."""

from math import atan2, cos, degrees, pi, radians, sin, tau

import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree
from mathutils.kdtree import KDTree

UP = Vector((0, 0, 1))
RADIUS = 1.05
PORTS = {
    # Hull datum, outward normal, wall thickness, yaw from the port-side fit.
    "L": ((-2.4, 0, 1.14), (-1, 0, 0), 0.24, 0),
    "R": ((2.4, 0, 1.14), (1, 0, 0), 0.24, pi),
    "Aft": ((0, -6, 1.14), (0, -1, 0), 0.20, pi / 2),
}


def gauge_transform(tag: str) -> Matrix:
    """Apply to the original left-hand sleeve, never to an already moved copy."""
    centre, _, _, yaw = PORTS[tag]
    return (
        Matrix.Translation(centre) @ Matrix.Rotation(yaw, 4, "Z") @ Matrix.Translation(-Vector(PORTS["L"][0]))
    )


def _meshes():
    parts = {}
    for obj in bpy.context.scene.objects:
        if obj.type != "MESH":
            continue
        points, faces = parts.setdefault(obj["assembly"], ([], []))
        base, world = len(points), obj.matrix_world
        points.extend(world @ v.co for v in obj.data.vertices)
        faces.extend(tuple(base + i for i in f.vertices) for f in obj.data.polygons)
    return parts


def _open_ship(parts):
    points, faces = [], []
    for name, (vertices, polygons) in parts.items():
        if name in ("Gauge", "DoorL", "DoorR", "DoorAft"):
            continue
        base = len(points)
        points.extend(vertices)
        faces.extend(tuple(base + i for i in f) for f in polygons)
    return BVHTree.FromPolygons(points, faces), points


def _near(label, measured, expected=0):
    if not abs(measured - expected) <= 0.001:
        raise ValueError(f"{label}: measured {measured:.6f}, expected {expected:.6f}")


def _section(tree, start, normal, radius, label, rays=192):
    """Opposing hits locate the real centre. Intermediate hits catch intrusions."""
    tangent = UP.cross(normal)
    hits = []
    for i in range(rays):
        angle = tau * i / rays
        direction = tangent * cos(angle) + UP * sin(angle)
        distance = tree.ray_cast(start, direction, radius + 0.1)[3]
        if distance is None:
            raise ValueError(f"{label}: open section at ray {i}")
        _near(f"{label} radius at ray {i}", distance, radius)
        hits.append(distance)
    u = (hits[0] - hits[rays // 2]) / 2
    v = (hits[rays // 4] - hits[3 * rays // 4]) / 2
    return start + tangent * u + UP * v, min(hits)


def _bore(tree, centre, normal, stations, label):
    (a, r), (b, s) = [_section(tree, centre + normal * d, normal, RADIUS, label) for d in stations]
    axis = (b - a).normalized()
    origin = a - axis * stations[0]
    _near(label + " axis", (axis - normal).length)
    _near(label + " centre", (origin - centre).length)
    return {"centre": tuple(origin), "axis": tuple(axis), "radius": min(r, s)}


def _port(tag, parts, fixed):
    datum, outward, wall, _ = PORTS[tag]
    centre, normal = Vector(datum), Vector(outward)
    points, faces = parts["Hatch" + tag]
    face = max((p - centre).dot(normal) for p in points)
    _near(tag + " hull face", face)
    hatch = _bore(
        BVHTree.FromPolygons(points, faces),
        centre + normal * face,
        normal,
        (0.042 - wall, -0.04),
        "Hatch" + tag,
    )
    plate = parts["Door" + tag]
    projection = max((p - centre).dot(normal) for p in plate[0])
    if tag != "Aft":
        _near(tag + " flush hatch outer limit", projection)
        if min((p - centre).dot(normal) for p in plate[0]) < -wall - 0.0001:
            raise ValueError(f"Door{tag}: closed hatch protrudes into the cabin")
    cap = BVHTree.FromPolygons(*plate)
    if cap.ray_cast(centre - normal * 0.3, normal, 1.3)[0] is None:
        raise ValueError(f"Door{tag}: closed axis is unobstructed")

    transform = gauge_transform(tag)
    sleeve, faces = parts["Gauge"]
    points = [transform @ p for p in sleeve]
    depths = [(p - centre).dot(normal) for p in points]
    _near(tag + " butt gap", min(depths) - face)
    _near(tag + " gauge reach", max(depths), 0.72)
    gauge = _bore(BVHTree.FromPolygons(points, faces), centre, normal, (0.042, 0.651), "Gauge " + tag)
    # Release the butt plane by 10 microns to exclude intentional contact.
    lifted = BVHTree.FromPolygons([p + normal * 0.00001 for p in points], faces)
    if lifted.overlap(fixed):
        raise ValueError(f"Gauge {tag} intersects the open ship")
    return {
        "hatch": hatch,
        "gauge": gauge,
        "reach": max(depths),
        "gap": min(depths) - face,
        "stowed_projection": projection,
    }


def _engine(tag, side, mesh, wall):
    tree = BVHTree.FromPolygons(*mesh)
    normal = Vector((0, -1, 0))
    root = Vector((1.69 * side, -6, 0.51))
    reach = max(root.y - p.y for p in mesh[0])
    _near("Engine" + tag + " reach", reach, 1.85)
    # The fixed 16-sided socket surrounds the removable throat at one station.
    hub = root + normal * 0.15
    socket, _ = _section(wall, hub, normal, 0.291, "Socket" + tag, 16)
    throat, _ = _section(tree, hub, normal, 0.277, "Throat" + tag, 64)
    _near(tag + " mount alignment", (socket - throat).length)
    lip, radius = _section(tree, root + normal * (reach - 0.019), normal, 0.43, "Bell" + tag, 64)
    axis = (lip - throat).normalized()
    _near(tag + " thrust axis", (axis - normal).length)
    return {
        "socket": tuple(socket),
        "exit": tuple(lip + axis * 0.019),
        "axis": tuple(axis),
        "radius": radius,
        "reach": reach,
    }


def _directional_error(left, right):
    tree = KDTree(len(right))
    for i, p in enumerate(right):
        tree.insert(p, i)
    tree.balance()
    return max(tree.find((-x, y, z))[2] for x, y, z in left)


def _mirror(left, right, label):
    # At a UV seam glTF splits a point into multiple vertices. Compare
    # physical positions in both directions, independently of indexing.
    if not left or not right:
        raise ValueError(f"{label}: unmatched pair")
    error = max(_directional_error(left, right), _directional_error(right, left))
    _near(label + " mirror error", error)
    return error


def _paired(parts, label):
    left, right = parts[label + "L"], parts[label + "R"]
    if sum(len(f) - 2 for f in left[1]) != sum(len(f) - 2 for f in right[1]):
        raise ValueError(f"{label}: asymmetric face counts")
    return _mirror(left[0], right[0], label)


def _passage(fixed, points, start, end, extensions):
    """Measure between datums and check the sleeves beyond the hull as well."""
    length = (end - start).length
    axis = (end - start).normalized()
    start = start - axis * extensions[0]
    end = end + axis * extensions[1]
    # A 0.1 mm release keeps the skin of the probe clear of the seal lands.
    n, radius = 96, RADIUS - 0.0001
    rim = [(UP * cos(tau * i / n) + UP.cross(axis) * sin(tau * i / n)) * radius for i in range(n)]
    faces = [tuple(range(n)), tuple(range(n, 2 * n))]
    for i in range(n):
        j = (i + 1) % n
        faces.append((i, j, n + j, n + i))
    tube = BVHTree.FromPolygons([p + v for p in (start, end) for v in rim], faces)
    # Surface overlap alone misses a small object wholly inside the passage.
    lo, hi = start.dot(axis), end.dot(axis)
    if fixed.overlap(tube) or any(
        (p - start).cross(axis).length < radius for p in points if lo < p.dot(axis) < hi
    ):
        raise ValueError(f"Obstructed passage from {start} to {end}")
    return length


def _walkway(fixed, points, centre, seat, sleeve):
    # The circular gauge checks the port only. The flat deck beyond it is
    # specified by the clearance required for walking with a carried load.
    start = centre.y + 0.48
    finish = seat - 0.001
    half_width = 0.67
    z0, z1 = 0.005, 2.02
    _passage(fixed, points, centre, Vector((0, start, centre.z)), (sleeve, 0.0))
    rect = [(-half_width, z0), (half_width, z0), (half_width, z1), (-half_width, z1)]
    verts = [(x, y, z) for y in (start, finish) for x, z in rect]
    faces = [(0, 1, 2, 3), (7, 6, 5, 4)]
    faces.extend((i, (i + 1) % 4, (i + 1) % 4 + 4, i + 4) for i in range(4))
    volume = BVHTree.FromPolygons(verts, faces)
    if fixed.overlap(volume) or any(
        abs(p.x) < half_width and start < p.y < finish and z0 < p.z < z1 for p in points
    ):
        raise ValueError("Obstructed centre aisle")
    return seat - centre.y, 2 * half_width


def _berth(parts):
    from quarters_bunk import AXLE

    pivot = Vector(AXLE)
    positions, faces = parts["Bunk"]
    obstacles = []
    polys = []
    for name in ("Nook", "Table", "Keepsakes", "AftWall", "PortWall", "Floor", "Roof"):
        vertices, local = parts[name]
        base = len(obstacles)
        polys.extend(tuple(base + i for i in face) for face in local)
        obstacles.extend(vertices)
    tree = BVHTree.FromPolygons(obstacles, polys)
    for angle in range(0, 91, 5):
        rotation = Matrix.Rotation(radians(-angle), 3, "Y")
        pose = [pivot + rotation @ (p - pivot) for p in positions]
        if any(p.x > -0.67 for p in pose) or tree.overlap(BVHTree.FromPolygons(pose, faces)):
            raise ValueError(f"Berth sweep blocked at {angle} degrees")
    return {"pivot": AXLE, "travel": 90, "positions": 19}


def _windscreen(parts):
    """Both eyes see the horizon above the actual controls through sloped glass."""
    glass = BVHTree.FromPolygons(*parts["Glass"])
    blockers = [BVHTree.FromPolygons(*parts[name]) for name in ("Bow", "Helm", "Roof")]
    angles = []
    for side in (-1, 1):
        eye = Vector((0.032 * side, 3.62, 1.205))
        for azimuth in (0, 8, 16):
            a = side * radians(azimuth)
            ray = Vector((sin(a), cos(a), 0))
            hit, normal, _, distance = glass.ray_cast(eye, ray, 3.1)
            if hit is None or any(tree.ray_cast(eye, ray, distance + 0.15)[0] for tree in blockers):
                raise ValueError(f"Obstructed windscreen at {azimuth} degrees, side {side}")
            angle = degrees(atan2(abs(normal.z), normal.xy.length))
            if not 30 < angle < 45:
                raise ValueError(f"Invalid windscreen rake: {angle:.2f} degrees")
            angles.append(angle)
    return {"rake_degrees": sum(angles) / len(angles), "clear_sightlines": len(angles)}


def verify() -> dict:
    bpy.context.view_layer.update()
    parts = _meshes()
    fixed, points = _open_ship(parts)
    ports = {tag: _port(tag, parts, fixed) for tag in PORTS}
    wall = BVHTree.FromPolygons(*parts["AftWall"])
    engines = {tag: _engine(tag, side, parts["Engine" + tag], wall) for tag, side in (("L", -1), ("R", 1))}
    symmetry = {name: _paired(parts, name) for name in ("Engine", "Hatch", "Door")}
    guides = [p for p in parts["AftWall"][0] if p.y < -6.001 and p.z < 1.41]
    symmetry["mounts"] = _mirror(guides, guides, "mounts")
    seat = min(p.y for p in parts["Seat"][0])
    if seat < 3:
        raise ValueError(f"Pilot seat intrudes into the aisle at y={seat:.4f}")
    centres = {tag: Vector(data["hatch"]["centre"]) for tag, data in ports.items()}
    cross = _passage(fixed, points, centres["L"], centres["R"], (ports["L"]["reach"], ports["R"]["reach"]))
    axial, width = _walkway(fixed, points, centres["Aft"], seat, ports["Aft"]["reach"])
    return {
        "ports": ports,
        "berth": _berth(parts),
        "aisle_width": width,
        "windscreen": _windscreen(parts),
        "engines": engines,
        "mirror_error": symmetry,
        "passage_lengths": {"cross": cross, "to_pilot": axial},
    }
