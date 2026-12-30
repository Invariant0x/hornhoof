"""The pressure seal, numbered gate, transfer concourse and freight lift."""

from terminal_detail import concourse
from terminal_parts import (
    BOTH,
    Z,
    block,
    bulkhead,
    conduit,
    exchanger,
    face,
    fasten,
    front,
    gallery,
    girder,
    jib,
    marker,
    member,
    roof_vent,
)
from shell_parts import rectangle
from terminal_ports import interface


def berth_stencil(k, y, z):
    """Faded non-emissive stencil on a replaceable pressure cover."""
    outer = rectangle(-0.475, -0.422, 0.023, 0.422, 0.067)
    inner = rectangle(-0.379, -0.328, -0.073, 0.328, 0.029)
    # Two continuous strokes. The clipped corners share vertices rather
    # than leaving an internal wall at every turn of the painted outline.
    lower = [
        *outer[:3],
        (outer[2][0], -0.016),
        (inner[2][0], -0.016),
        *reversed(inner[:3]),
        inner[7],
        (inner[7][0], -0.016),
        (outer[7][0], -0.016),
        outer[7],
    ]
    for stroke in (lower, [(a, -b) for a, b in reversed(lower)]):
        front(k, -7.839, [(y + a, z + b) for a, b in stroke], 0.006, "chalk")
    one = [
        (0.165, -0.422),
        (0.485, -0.422),
        (0.485, -0.338),
        (0.379, -0.338),
        (0.379, 0.422),
        (0.279, 0.422),
        (0.132, 0.258),
        (0.132, 0.154),
        (0.272, 0.289),
        (0.272, -0.338),
        (0.165, -0.338),
    ]
    front(k, -7.839, [(y + a, z + b) for a, b in one], 0.006, "chalk")
    # A few losses in the paint film along the removable edge and outer stroke.
    for u, v, length in (
        (-0.412, 0.162, 0.103),
        (-0.242, -0.373, 0.084),
        (0.317, -0.165, 0.096),
        (0.282, 0.28, 0.062),
    ):
        face(k, -7.837, y + u, z + v, length, 0.012, 0.004, "cold")


def buffer_bank(k):
    """A pair of accumulator bottles and their common return and isolation manifold."""
    for i, y in enumerate((-3.254, -2.764)):
        r = 0.144 if i else 0.177
        x = -7.773
        profile = [
            (-0.886, 0.037),
            (-0.741, 0.051),
            (-0.694, r * 0.73),
            (-0.614, r),
            (0.528, r),
            (0.612, r * 0.82),
            (0.656, 0.061),
            (0.807, 0.052),
        ]
        k.lathe((x, y, 1.306), Z, profile, "oil" if i else "iron", n=16)
        for v in (0.872, 1.661):
            k.cyl((x, y, v), r + 0.025, 0.092, "grout", Z, 16)
            k.cyl((x, y, v + 0.017), r + 0.029, 0.032, "rib", Z, 16)
        k.cyl((x, y, 2.060), 0.078, 0.118, "rib", Z, 8)
        k.pipe(
            [(x, y, 2.077), (x, y, 2.257), (x - 0.024, y, 2.319), (x - 0.081, y, 2.364), (-8.083, y, 2.364)],
            0.039,
            "rust",
            n=8,
        )
        k.pipe([(x, y, 0.486), (x, y, 0.318), (x - 0.053, y, 0.241), (-8.051, y, 0.241)], 0.036, "rib", n=8)
        for level in (0.78, 1.751):
            face(k, -7.742, y, level, 0.299, 0.116, 0.318, "carbon", 0.019)
    for v in (0.534, 2.184):
        face(k, -7.523, -3.015, v, 1.086, 0.038, 0.066, "iron")
        for s in BOTH:
            face(k, -7.514, -3.015 + s * 0.524, v, 0.045, 0.092, 0.513, "sheet", 0.017)


def gate_number(k):
    """A protected valve bay next to the pressure lock, with the berth ID on its cover."""
    bulkhead(k, -7.975, -3.714, 1.317, 3.248, 3.15, "carbon", 0.176)
    face(k, -7.948, -3.086, 1.288, 1.249, 2.802, 0.078, "void", 0.11)
    for y in (-5.281, -3.669, -2.441):
        face(k, -7.779, y, 1.331, 0.077, 2.883, 0.265, "iron", 0.028)
        for z in (0.411, 1.522, 2.331):
            fasten(k, -7.778, y, z, 0.034)
    for z in (-0.054, 2.728):
        face(k, -7.821, -3.825, z, 2.927, 0.107, 0.233, "rib", 0.032)
    bulkhead(k, -7.843, -4.464, 1.893, 1.507, 1.482, "cold", 0.093, True)
    berth_stencil(k, -4.478, 1.931)
    face(k, -7.823, -4.481, 1.327, 1.065, 0.022, 0.045, "rust")
    exchanger(k, -7.825, -4.473, 0.579, 1.421, 0.934, 8)
    buffer_bank(k)
    face(k, -7.588, -4.292, 2.771, 1.987, 0.077, 0.551, "iron", 0.029, 0.007)
    face(k, -7.712, -4.401, 2.726, 0.648, 0.023, 0.064, "room", 0.008)
    for side in BOTH:
        y = -4.291 + side * 0.747
        member(k, (-7.976, y, 2.428), (-7.646, y, 2.762), 0.042, "sheet")


def apron(k):
    # Stepped man-rated decks overlook the dark arc of the service well.
    block(k, -11.391, -1.484, 0.892, 5.221, 9.226, 5.591, "carbon", 0.711, 0.059)
    bulkhead(k, -8.691, 0, 1.038, 4.25, 4.136, "iron", 0.437, True)
    face(k, -8.543, 0, 1.12, 3.91, 3.838, 0.322, "grout", 0.613, 0.024)
    face(k, -8.477, 0, 1.12, 3.738, 3.69, 0.133, "iron", 0.615)
    block(k, -8.834, -3.719, 1.089, 1.621, 3.186, 3.91, "iron", 0.243, 0.039)
    for y in (-5.474, -2.027, 2.033):
        face(k, -7.804, y, 1.045, 0.192, 4.285, 1.477, "iron", 0.093)
        face(k, -7.761, y, 0.882, 0.13, 3.784, 0.077, "grout", 0.041)
        for z in (-0.606, 2.556):
            face(k, -7.666, y, z, 0.283, 0.158, 0.222, "sheet", 0.021)
            fasten(k, -7.658, y, z, 0.065)
    block(k, -9.18, -1.397, -1.224, 3.355, 8.45, 0.567, "iron", 0.352, 0.044)
    block(k, -8.191, -1.441, -0.906, 1.525, 8.126, 0.155, "rib", 0.152, 0.016)
    for i in range(9):
        y = -5.076 + i * 0.904
        block(k, -7.976, y, -0.792, 0.784, 0.873, 0.073, "sheet" if i % 4 else "iron", 0.072)
        face(k, -7.473, y, -1.22, 0.849, 0.303, 0.083, "carbon", 0.066)
        if i % 3 == 0:
            marker(k, -7.427, y, -1.233, "room", 0.418)
    face(k, -8.107, 2.593, 0.957, 0.879, 3.766, 1.459, "carbon", 0.121)
    exchanger(k, -8.044, 2.581, 1.316, 0.74, 1.979, 10)
    for i in range(4):
        face(k, -7.836, 2.584, 0.036 + 0.152 * i, 0.483, 0.069, 0.298, "ochre")
    gallery(k, -8.683, -1.452, 3.449, 7.982, 13, 1, 0.58)
    for y in (-5.814, -1.73, 2.554):
        face(k, -8.196, y, 3.597, 0.404, 1.124, 1.272, "iron", 0.127, 0.032)
        jib(k, -7.84, y, 4.011)
    block(k, -10.854, -1.406, 4.062, 4.932, 9.443, 0.375, "iron", 0.631, 0.061)
    block(k, -10.937, -1.384, 4.287, 4.379, 8.731, 0.167, "cold", 0.434, 0.033)
    for y in (-3.376, 0.522):
        roof_vent(k, -10.873, y, 4.368, 2.31, 2.446)
    for y in (-5.248, 2.424):
        block(k, -10.963, y, 4.461, 3.72, 0.253, 0.222, "rib", 0.059)
        block(k, -10.963, y, 4.577, 0.866, 0.122, 0.049, "ochre")


def substructure(k):
    # Recess the cross-girders behind the berth instead of running a solid
    # blank wall down behind the main ship silhouette.
    girder(k, -10.246, -8.664, 4.027, -3.123, 2.126, 6)
    for z, r, mat in ((-2.647, 0.191, "rust"), (-3.266, 0.281, "iron"), (-3.82, 0.114, "rib")):
        conduit(k, -10.175, -8.874, 4.416, z, r, mat)
    for y in (-5.042, -2.06, 2.134):
        member(k, (-9.568, y, -4.14), (-7.91, y, -1.42), 0.372, "sheet")
        member(k, (-9.568, y, -3.12), (-7.91, y, -1.42), 0.116, "ochre")
    block(k, -12.368, -1.196, -4.806, 5.749, 12.286, 1.016, "carbon", 0.516, 0.068)
    gallery(k, -9.411, -2.24, -4.875, 9.073, 17, 6, 0.47)
    for y in (-5.518, -2.132, 1.226):
        bulkhead(k, -9.295, y, -5.893, 3.212, 0.937, "iron", 0.125)
        face(k, -9.196, y, -5.854, 1.67, 0.29, 0.176, "void", 0.074)
        for j in range(3):
            face(k, -9.082, y + (j - 1) * 0.471, -5.866, 0.347, 0.356, 0.177, "sheet", 0.04)
    block(k, -13.344, -1.212, -5.871, 7.77, 12.412, 1.055, "cold", 0.581, 0.048)
    block(k, -13.163, -0.42, -6.619, 6.633, 10.346, 0.66, "iron", 0.42, 0.036)


def lift(k):
    y = -6.754
    block(k, -10.372, y, -1.567, 3.982, 2.517, 10.322, "grout", 0.492, 0.067)
    face(k, -8.321, y, -1.416, 2.146, 9.722, 0.196, "void", 0.224)
    for side in BOTH:
        u = y + side * 1.066
        face(k, -7.714, u, -1.531, 0.163, 10.673, 1.05, "iron", 0.074, 0.0055)
        face(k, -7.688, u, -1.431, 0.102, 10.298, 0.091, "grout")
        k.cyl((-7.991, y + side * 0.796, -1.44), 0.042, 9.66, "rib", Z, 10)
        k.cyl((-8.193, y + side * 0.348, -1.45), 0.029, 9.616, "grease", Z, 8)
        for z in (-5.874, -3.56, -1.949, 0.201, 2.235):
            face(k, -7.636, u, z, 0.233, 0.149, 0.369, "iron", 0.039)
            face(k, -7.598, u, z, 0.056, 0.027, 0.06, "room")
    block(k, -8.588, y, -2.337, 1.589, 1.991, 2.993, "iron", 0.216, 0.038)
    # Ventilated counterweight enclosure, with no landing or personnel access.
    exchanger(k, -7.698, y, -2.313, 1.569, 2.209, 13)
    for z in (3.134, -6.62):
        block(k, -9.789, y, z, 4.215, 2.734, 0.563, "iron", 0.151, 0.042)
        marker(k, -7.536, y, z, "ice")


def pressure_lines(k):
    """Separate metered coolant risers pass behind each guide post of the gate."""
    for side in BOTH:
        u = 2.125 * side
        for j, r in enumerate((0.089, 0.061)):
            v = u + (j - 0.5) * 0.153
            k.pipe(
                [
                    (-8.46, v, -0.659),
                    (-8.039, v, -0.659),
                    (-7.901, v, -0.57),
                    (-7.749, v, -0.352),
                    (-7.749, v, 2.157),
                    (-7.853, v, 2.308),
                    (-8.349, v, 2.479),
                    (-8.608, v, 2.723),
                ],
                r,
                "rust" if j else "rib",
                n=10,
            )
            for z in (-0.209, 0.714, 2.009):
                k.cyl((-7.749, v, z), r + 0.024, 0.109 - 0.003 * j, "carbon", Z, 10)
                k.cyl((-7.749, v, z), r + 0.028, 0.044 - 0.003 * j, "sheet", Z, 10)
        for z in (0.242, 1.648):
            face(k, -7.612, u, z, 0.432, 0.065, 0.249, "iron", 0.0305)
            fasten(k, -7.599, u, z, 0.039)
    # Load path into the upper ring, offset to leave the arm envelope clear.
    face(k, -7.874, 0, 3.025, 2.973, 0.259, 0.885, "carbon", 0.096, 0.019)
    for side in BOTH:
        member(k, (-7.915, side * 1.83, 1.638), (-7.915, side * 1.202, 2.997), 0.169, "sheet")
        face(k, -7.798, side * 0.994, 3.042, 0.486, 0.22, 0.178, "rib", 0.047)
        fasten(k, -7.785, side * 0.994, 3.042, 0.058)
    marker(k, -7.706, 0, 3.024, "room", 0.908)


def headworks(k):
    # The cable bridge is carried above the roof vents by three pier caps.
    girder(k, -10.158, -6.284, 3.72, 5.326, 1.291, 6)
    conduit(k, -10.082, -6.363, 3.922, 5.375, 0.186, "rust")
    for u in (-5.478, -1.447, 2.554):
        block(k, -10.152, u, 4.641, 1.986, 0.524, 0.749, "cold", 0.086, 0.032)
        member(k, (-10.586, u, 4.461), (-9.428, u, 5.806), 0.173, "rib")
    block(k, -10.155, -1.272, 6.206, 2.344, 10.32, 0.296, "iron", 0.272, 0.037)
    for i in range(6):
        y = -5.47 + 1.68 * i
        block(k, -10.019, y, 6.401, 1.977, 1.646, 0.118, "cold" if i != 3 else "sheet", 0.109)
        if i in (0, 3, 5):
            face(k, -8.918, y, 6.25, 0.587, 0.136, 0.268, "ochre")
    # Slotted rail and paired status lamps along the edge of the loading apron.
    for side in BOTH:
        for dz in (0, 0.2):
            k.rod(
                (-7.521, side * 1.632, -0.598 + dz), (-7.521, side * 2.338, -0.598 + dz), 0.034, "bright", 8
            )
        for p in (1.635, 2.32):
            k.rod((-7.521, side * p, -0.809), (-7.521, side * p, -0.367), 0.045, "sheet", 8)
    for u in (-5.017, -3.981, -2.924):
        face(k, -7.604, u, -0.532, 0.997, 0.498, 0.544, "iron", 0.086, 0.008)
        face(k, -7.563, u, -0.542, 0.668, 0.169, 0.097, "grout", 0.034)
        for s in BOTH:
            face(k, -7.551, u + s * 0.152, -0.53, 0.185, 0.088, 0.037, "rust")


def build(k):
    k.group("G01_Concourse")
    apron(k)
    interface(k)
    gate_number(k)
    substructure(k)
    lift(k)
    headworks(k)
    pressure_lines(k)
    concourse(k)
