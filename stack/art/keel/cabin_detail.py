"""Furniture specific to pilot cabin 01, in deck coordinates (metres)."""


def pilot_interior():
    assert (unit, gate, part) == (1, 0, "Interior")
    deck_mesh = groups["Cabin"]

    # These finishes are local to this room. The material IDs are also used
    # to keep the highlights on polished edges responsive to the camera.
    def finish(label, colour, metal=0.0, roughness=0.45, kind=1, glow=0):
        m = material("Cabin · " + label, colour, metal, roughness, glow)
        fixture_codes[m] = kind
        return m

    polished = finish("Polished steel", "b9cee0", 0.86, 0.22, 10)
    tin = finish("Spun steel", "9db5cd", 0.63, 0.329, 10)
    brushed = finish("Satin nickel", "76899a", 0.61, 0.414, 10)
    pewter = finish("Pewter", "53616b", 0.56, 0.397, 10)
    chrome = finish("Bright nickel", "dce9ed", 0.84, 0.184, 10)
    copper = finish("Burnished brass", "b8793d", 0.59, 0.319)
    collar = finish("Darkened brass", "87623f", 0.63, 0.414)
    ceramic = finish("Bone china", "ecd9b6", 0.019, 0.244, 11)
    ivory = finish("Eggshell", "c9d3c9", 0.03, 0.255, 11)
    porcelain = finish("Blue enamel", "719395", 0.1, 0.243, 11)
    tea = finish("Tea", "573017", 0.073, 0.165, 11)
    varnish = finish("Canister lacquer", "485a62", 0.215, 0.33)
    basalt = finish("Graphite", "2d3136", 0.31, 0.464)
    handle = finish("Bakelite", "231e1d", 0.074, 0.29)
    gasket = finish("Compressed gasket", "13161a", 0.05, 0.81)
    heating = finish("Heater", "e97937", 0.03, 0.48, 6, 0.739)
    diode = finish("Pilot lamp", "ff9c36", 0.01, 0.5, 6, 2.44)
    seams = finish("Welt", "976846", 0, 0.76, 4)
    hide = finish("Saddle leather", "653b28", 0.013, 0.542, 4)
    hide_dark = finish("Headrest", "3c2927", 0.004, 0.716, 4)
    fabric = finish("Tea towel", "af9877", 0, 0.922, 4)
    canvas_red = finish("Wine dye", "744032", 0, 0.938, 4)
    rim_blue = finish("Enamel rim", "2f4d55", 0.25, 0.316, 11)
    ash = finish("Oiled walnut", "79513a", 0.038, 0.454, 8)
    floor_fabric = finish("Woven wool", "513733", 0, 0.968, 4)

    def grain(m, colour, scale, strength, contrast):
        tree = mats[m].node_tree
        pp = tree.nodes["Principled BSDF"]
        coords = tree.nodes.new("ShaderNodeTexCoord")
        stretch = tree.nodes.new("ShaderNodeVectorMath")
        stretch.operation = "MULTIPLY"
        stretch.inputs[1].default_value = scale
        tree.links.new(coords.outputs["Object"], stretch.inputs[0])
        noise = tree.nodes.new("ShaderNodeTexNoise")
        noise.inputs["Scale"].default_value = 1
        noise.inputs["Detail"].default_value = 2.5
        noise.inputs["Roughness"].default_value = 0.58
        noise.inputs["Distortion"].default_value = 0.121
        tree.links.new(stretch.outputs[0], noise.inputs["Vector"])
        tones = tree.nodes.new("ShaderNodeValToRGB")
        for i, a in enumerate([1 - contrast, 1 + contrast]):
            tones.color_ramp.elements[i].position = 0.25 + i * 0.5
            tones.color_ramp.elements[i].color = tuple(c * a for c in rgb(colour)[:3]) + (1.0,)
        tree.links.new(noise.outputs["Fac"], tones.inputs[0])
        tree.links.new(tones.outputs[0], pp.inputs["Base Color"])
        bump = tree.nodes.new("ShaderNodeBump")
        bump.inputs["Strength"].default_value = strength
        bump.inputs["Distance"].default_value = 0.0025
        tree.links.new(noise.outputs["Fac"], bump.inputs["Height"])
        tree.links.new(bump.outputs[0], pp.inputs["Normal"])

    grain(ash, "79513a", (3.7, 76.0, 45.0), 0.229, 0.36)
    grain(hide, "653b28", (112.0, 109.0, 117.0), 0.151, 0.194)
    grain(floor_fabric, "513733", (94.0, 114.0, 96.0), 0.33, 0.229)
    grain(brushed, "76899a", (9.2, 169.0, 26.0), 0.052, 0.112)

    def density(begin, factor):
        # Later requests override this region's default density.
        deck_mesh.uv_ranges.append((begin, len(deck_mesh.verts), 1 + (factor - 1) * 0.33))

    def smooth(first):
        deck_mesh.smooth.update(range(first, len(deck_mesh.faces)))

    def spin(pos, steps, metal, sides=20, axis=Z, caps=True):
        first = len(deck_mesh.faces)
        lathe(pos, axis, steps, metal, sides, caps)
        smooth(first + (2 if caps else 0))

    def tube(points, r, metal, n=8, cap=True):
        # Parallel-transported section prevents the angular joints that
        # would otherwise appear where curved handles meet tight bends.
        path = [V(p) for p in points]
        rings = []
        radii = r if isinstance(r, (tuple, list)) else [r] * len(path)
        for k, v in enumerate(path):
            axis = (path[min(k + 1, len(path) - 1)] - path[max(0, k - 1)]).normalized()
            if k == 0:
                b = axis.orthogonal().normalized()
            else:
                b = (b - axis * b.dot(axis)).normalized()
            c = axis.cross(b)
            rings.append([v + radii[k] * (b * cos(j * tau / n) + c * sin(j * tau / n)) for j in range(n)])
        first = len(deck_mesh.faces)
        loft(rings, metal, cap)
        smooth(first + (2 if cap else 0))

    def ring(x, y, h, r, a, m, n=24):
        spin(
            (x, y, h),
            [
                (dz, r + dr)
                for dz, dr in [
                    (-a, 0),
                    (-a * 0.47, a),
                    (0.47 * a, a),
                    (a, 0),
                    (0.47 * a, -a),
                    (-a * 0.47, -a),
                    (-a, 0),
                ]
            ],
            m,
            n,
            Z,
            False,
        )

    def machine_screw(x, y, h, r=0.013, m=tin):
        cyl(x, y, h, r, 0.009, m, Z, 8)
        box(x, y, h + 0.005, r * 1.24, r * 0.236, 0.0018, black, 0, 0.471)

    def c_handle(x, y, z, direction, cer):
        # Rolled loop angled individually for each setting.
        path = [
            (*local(x, y, direction, u, 0), z + h)
            for u, h in [
                (0.066, 0.137),
                (0.076, 0.138),
                (0.093, 0.14),
                (0.113, 0.133),
                (0.121, 0.115),
                (0.117, 0.095),
                (0.108, 0.078),
                (0.089, 0.061),
                (0.072, 0.054),
                (0.064, 0.054),
            ]
        ]
        tube(path, [0.013, 0.011, 0.01, 0.011, 0.011, 0.01, 0.009, 0.009, 0.01, 0.012], cer)

    def teacup(x, y, z, direction, cer, trim, fraction):
        start = len(deck_mesh.verts)
        spin(
            (x, y, z),
            [
                (0, 0.048),
                (0.005, 0.053),
                (0.012, 0.053),
                (0.018, 0.06),
                (0.036, 0.065),
                (0.112, 0.068),
                (0.147, 0.07),
                (0.154, 0.071),
                (0.16, 0.069),
                (0.162, 0.066),
                (0.158, 0.063),
                (0.145, 0.062),
                (0.044, 0.057),
                (0.026, 0.049),
                (0.024, 0.036),
            ],
            cer,
            26,
        )
        spin((x, y, z), [(0.137, 0.07), (0.143, 0.0705)], trim, 26, Z, False)
        ring(x, y, z + 0.158, 0.068, 0.0032, trim, 26)
        # Slightly concave liquid surface and meniscus inside the open lip.
        liquid = 0.09 + 0.044 * fraction
        spin(
            (x, y, z),
            [(liquid - 0.003, 0.056), (liquid + 0.002, 0.061), (liquid, 0.048), (liquid - 0.001, 0.024)],
            tea,
            24,
        )
        c_handle(x, y, z, direction, cer)
        spin((x, y, z), [(0.02, 0.062), (0.024, 0.0635)], trim, 26, Z, False)
        density(start, 4.0)

    def flask(x, y, z):
        start = len(deck_mesh.verts)
        spin(
            (x, y, z),
            [
                (0, 0.068),
                (0.009, 0.079),
                (0.039, 0.081),
                (0.273, 0.08),
                (0.306, 0.071),
                (0.329, 0.052),
                (0.36, 0.05),
            ],
            copper,
            28,
        )
        spin((x, y, z), [(0.006, 0.078), (0.014, 0.083), (0.038, 0.084), (0.042, 0.082)], tin, 28, Z, False)
        spin(
            (x, y, z), [(0.055, 0.079), (0.065, 0.083), (0.246, 0.083), (0.251, 0.079)], hide, 28, Z, False
        )
        for h in [0.068, 0.241]:
            spin((x, y, z), [(h, 0.084), (h + 0.005, 0.084)], seams, 28, Z, False)
        for h in [0.16, 0.177, 0.194]:
            box(x - 0.017, y - 0.083, z + h, 0.049, 0.006, 0.005, copper)
        spin(
            (x, y, z),
            [(0.278, 0.081), (0.304, 0.078), (0.325, 0.062), (0.33, 0.061)],
            polished,
            28,
            Z,
            False,
        )
        spin(
            (x, y, z),
            [(0.325, 0.051), (0.333, 0.058), (0.343, 0.058), (0.35, 0.061), (0.409, 0.061), (0.417, 0.052)],
            brushed,
            24,
        )
        ring(x, y, z + 0.354, 0.061, 0.004, chrome)
        spin((x, y, z), [(0.417, 0.043), (0.424, 0.04)], copper, 24)
        for k in range(13):
            a = tau * k / 13
            cyl(x + 0.061 * cos(a), y + 0.061 * sin(a), z + 0.389, 0.0024, 0.035, pewter, Z, 5)

        density(start, 3.75)

    def pressure_kettle(x, y, z):
        start = len(deck_mesh.verts)
        # Dark inner wall, pale nickel belly, polished seams, spun removable lid.
        spin(
            (x, y, z),
            [
                (0, 0.108),
                (0.008, 0.137),
                (0.029, 0.151),
                (0.052, 0.157),
                (0.131, 0.161),
                (0.151, 0.159),
                (0.186, 0.151),
                (0.209, 0.143),
                (0.222, 0.125),
                (0.231, 0.102),
                (0.236, 0.091),
            ],
            tin,
            40,
        )
        spin(
            (x, y, z),
            [
                (0.017, 0.145),
                (0.029, 0.155),
                (0.051, 0.162),
                (0.074, 0.165),
                (0.109, 0.167),
                (0.145, 0.166),
                (0.174, 0.16),
                (0.188, 0.154),
            ],
            polished,
            40,
            Z,
            False,
        )
        ring(x, y, z + 0.034, 0.157, 0.005, brushed, 36)
        ring(x, y, z + 0.196, 0.15, 0.0038, chrome, 36)
        spin((x, y, z), [(0.231, 0.102), (0.238, 0.107), (0.243, 0.105), (0.244, 0.1)], collar, 32)
        spin((x, y, z), [(0.244, 0.105), (0.25, 0.094), (0.262, 0.061), (0.266, 0.031)], polished, 32)
        ring(x, y, z + 0.248, 0.097, 0.004, chrome, 32)
        spin(
            (x, y, z),
            [(0.265, 0.024), (0.283, 0.018), (0.294, 0.033), (0.305, 0.034), (0.308, 0.025)],
            handle,
            20,
        )
        cyl(x, y, z + 0.311, 0.012, 0.005, copper, Z, 12)
        # Profiled gooseneck welded to the right shoulder. The mouth stays hollow.
        axis = -0.319
        path = [
            (*local(x, y, axis, u, 0), z + h)
            for u, h in [
                (0.129, 0.096),
                (0.17, 0.11),
                (0.196, 0.132),
                (0.214, 0.169),
                (0.223, 0.2),
                (0.233, 0.223),
                (0.25, 0.245),
                (0.271, 0.257),
                (0.289, 0.264),
            ]
        ]
        tube(path, [0.054, 0.052, 0.043, 0.034, 0.03, 0.028, 0.026, 0.026, 0.03], tin, 16, False)
        v = (V(path[-1]) - V(path[-2])).normalized()
        spin(
            path[-1],
            [(-0.006, 0.029), (0.003, 0.032), (0.006, 0.029), (0.006, 0.024), (-0.013, 0.023)],
            polished,
            20,
            v,
            False,
        )
        cyl(*(V(path[-1]) - v * 0.012), 0.023, 0.002, gasket, v, 18)
        # Arch with true side pivots and an insulating grip.
        length = 0.145
        for sign in [-1, 1]:
            xx = x + sign * length
            cyl(xx, y, z + 0.18, 0.029, 0.032, collar, X, 18)
            cyl(xx + sign * 0.021, y, z + 0.18, 0.017, 0.011, polished, X, 12)

        def point(q):
            return x + 0.155 * cos(pi * q), y + 0.011 * sin(pi * q), z + 0.186 + 0.245 * sin(pi * q)

        tube([point(k / 22) for k in range(23)], 0.012, polished, 10)
        tube(
            [point(0.218 + k * 0.047) for k in range(13)],
            [0.015, 0.021] + [0.023] * 9 + [0.021, 0.015],
            handle,
            12,
        )
        for q in [0.215, 0.78]:
            a, b = V(point(q)), V(point(q + 0.016))
            cyl(*((a + b) * 0.5), 0.019, (b - a).length, copper, b - a, 12)

        density(start, 4.0)

    def cooktop():
        x, y = 4.947, -0.703
        box(x, y, 1.04, 0.691, 0.71, 0.028, gasket, 0.007)
        box(x, y, 1.058, 0.675, 0.693, 0.02, basalt, 0.005)
        spin((x, y, 1.068), [(0, 0.245), (0.014, 0.259), (0.026, 0.252), (0.032, 0.227)], brushed, 28)
        spin((x, y, 1.1), [(0, 0.222), (0.01, 0.211), (0.017, 0.194)], gasket, 28)
        ring(x, y, 1.103, 0.224, 0.005, heating, 32)
        for k in range(4):
            a = pi / 4 + k * pi / 2
            box(x + 0.184 * cos(a), y + 0.184 * sin(a), 1.111, 0.17, 0.026, 0.028, pewter, 0, a)
            machine_screw(x + 0.292 * cos(a) * 1.401, y + 0.293 * sin(a) * 1.391, 1.071, 0.009, brushed)
        box(x, -1.092, 0.988, 0.647, 0.067, 0.092, basalt, 0.011)
        for k in range(4):
            xx = x + (k - 1.5) * 0.157
            cyl(xx, -1.137, 0.988, 0.034, 0.026, brushed, Y, 12)
            cyl(xx, -1.152, 0.988, 0.028, 0.014, handle, Y, 12)
            box(xx + 0.009, -1.16, 0.995, 0.005, 0.003, 0.018, tin)
            cyl(xx + 0.052, -1.13, 0.989, 0.007, 0.011, diode if k == 0 else black, Y, 8)
        pressure_kettle(4.935, -0.694, 1.125)

    def round_rim(x, y, w, d, r, z, n=4):
        return [
            (
                x + sx * (w / 2 - r) + r * cos((i + j / n) * pi / 2),
                y + sy * (d / 2 - r) + r * sin((i + j / n) * pi / 2),
                z,
            )
            for i, (sx, sy) in enumerate([(1, 1), (-1, 1), (-1, -1), (1, -1)])
            for j in range(n + 1)
        ]

    def sink():
        x, y = 3.614, -0.734
        profile = [
            (0.718, 0.464, 0.071, 1.024),
            (0.716, 0.463, 0.073, 1.044),
            (0.694, 0.448, 0.069, 1.049),
            (0.662, 0.411, 0.071, 1.046),
            (0.642, 0.392, 0.067, 1.028),
            (0.591, 0.343, 0.06, 0.895),
            (0.552, 0.311, 0.043, 0.883),
        ]
        first = len(deck_mesh.faces)
        loft([round_rim(x, y, *s) for s in profile], tin, False)
        smooth(first)
        box(x, y, 0.876, 0.554, 0.318, 0.016, brushed, 0.004, cut=0.041)
        cyl(x + 0.142, y, 0.887, 0.062, 0.011, polished, Z, 16)
        cyl(x + 0.142, y, 0.894, 0.042, 0.005, black, Z, 16)
        for k in range(5):
            box(x + 0.142, y + (k - 2) * 0.013, 0.897, 0.071 - 0.009 * abs(k - 2), 0.005, 0.003, chrome)
        for dx in [-0.143, 0.117]:
            cyl(x + dx, -0.443, 1.053, 0.04, 0.051, pewter, Z, 16)
            cyl(x + dx, -0.443, 1.087, 0.023, 0.03, tin, Z, 12)
        a = x + 0.117
        faucet_start = len(deck_mesh.verts)
        # Continuous bent pipe with an aerator directly above the bowl.
        points = [(a, -0.443, 1.088), (a, -0.443, 1.272)]
        for i in range(11):
            q = pi * i / 10
            points.append((a + 0.057 * (1 - cos(q)) / 2, -0.577 + 0.134 * cos(q), 1.293 + 0.136 * sin(q)))
        points.append((a + 0.057, -0.711, 1.261))
        tube(points, 0.019, polished, 12)
        for h, r in [(1.258, 0.025), (1.242, 0.023)]:
            cyl(a + 0.057, -0.711, h, r, 0.017, tin if h > 1.17 else handle, Z, 16)
        cyl(x - 0.143, -0.443, 1.115, 0.041, 0.039, copper, Z, 14)
        box(x - 0.179, -0.443, 1.141, 0.144, 0.035, 0.023, polished, 0.005)
        cyl(x - 0.215, -0.443, 1.155, 0.01, 0.005, blue, Z, 8)

        density(faucet_start, 3.72)

    def pantry():
        # Hinged lockers with folded door lips and sprung catches.
        for i, x in enumerate([2.38, 2.853]):
            box(x, -0.572, 1.123, 0.47, 0.461, 2.169, basalt, 0.022)
            box(x, -0.814, 1.15, 0.432, 0.061, 1.965, pewter, 0.013)
            box(x, -0.846, 1.41, 0.358, 0.014, 1.245, basalt, 0.003)
            box(x, -0.856, 1.373, 0.33, 0.01, 1.143, iron)
            box(x, -0.851, 0.443, 0.336, 0.025, 0.346, basalt, 0.006)
            for j in range(5):
                box(x, -0.865, 1.923 - j * 0.058, 0.226, 0.027, 0.027, gasket)
                box(x, -0.881, 1.936 - j * 0.058, 0.231, 0.032, 0.009, brushed)
            for j in range(3):
                box(x, -0.868, 0.531 - j * 0.079, 0.204, 0.019, 0.034, black)
            for h in [0.338, 1.939]:
                cyl(x + 0.202, -0.858, h, 0.022, 0.137, brushed, Z, 10)
            box(x - 0.127, -0.876, 1.15, 0.082, 0.028, 0.243, black, 0.005)
            for dz in [-0.084, 0.084]:
                cyl(x - 0.127, -0.901, 1.15 + dz, 0.016, 0.061, collar, Y, 8)
            cyl(x - 0.127, -0.935, 1.15, 0.015, 0.201, copper, Z, 12)
            box(x, -0.873, 1.539, 0.171, 0.017, 0.063, tin)
            box(x, -0.885, 1.541, 0.126, 0.012, 0.029, basalt)
            for j in range(i + 1):
                box(x + (j - i * 0.5) * 0.039, -0.895, 1.541, 0.018, 0.011, 0.019, linen)
            for ss in [-1, 1]:
                cyl(x + ss * 0.158, -0.853, 2.064, 0.011, 0.021, brushed, Y, 6)
        # Counter segments frame a real opening so the sink drains below the top.
        x0, x1, y0, y1 = 3.1, 5.656, -1.0855, -0.2965
        for a, b, c, d in [
            (x0, 3.285, y0, y1),
            (3.943, x1, y0, y1),
            (3.285, 3.943, y0, -0.938),
            (3.285, 3.943, -0.53, y1),
        ]:
            box((a + b) * 0.5, (c + d) * 0.5, 0.975, b - a, d - c, 0.102, pewter, 0.006)
        for h, l, m in [(0.926, 0.037, collar), (1.02, 0.019, brushed)]:
            box(4.378, -1.09, h, 2.551, 0.028, l, m, 0.004)
        box(4.382, -0.307, 1.071, 2.536, 0.047, 0.102, brushed, 0.008)
        box(4.391, -0.673, 0.099, 2.402, 0.541, 0.121, coal, 0.011)
        for n in range(5):
            x = 3.385 + 0.498 * n
            box(x, -0.649, 0.455, 0.496, 0.728, 0.766, basalt, 0.013)
            box(x, -1.027, 0.505, 0.452, 0.062, 0.783, heavy if n % 2 else iron, 0.01)
            if n in [0, 1]:
                box(x, -1.069, 0.449, 0.371, 0.029, 0.513, basalt, 0.004)
                box(x, -1.087, 0.449, 0.336, 0.014, 0.471, iron)
            else:
                for j in range(3):
                    h = 0.241 + j * 0.256
                    box(x, -1.061, h, 0.427, 0.021, 0.231, basalt, 0.004)
                    box(x, -1.077, h, 0.402, 0.016, 0.211, iron if j == 1 else heavy)
                    box(x, -1.089, h + 0.039, 0.146, 0.015, 0.026, black)
                    box(x, -1.099, h + 0.051, 0.164, 0.027, 0.018, collar)
            for h in [0.215, 0.711]:
                cyl(x - 0.203, -1.064, h, 0.014, 0.091, brushed, Z, 8)
            if n in [0, 1]:
                box(x, -1.061, 0.786, 0.298, 0.025, 0.064, black, 0.004)
                for j in [-1, 1]:
                    cyl(x + 0.125 * j, -1.112, 0.78, 0.016, 0.078, brushed, Y, 8)
                cyl(x, -1.156, 0.78, 0.015, 0.278, copper, X, 10)
        # A hemmed cloth drapes over the second handle in shallow folds.
        cloth = []
        path = [
            (-1.112, 0.568),
            (-1.121, 0.783),
            (-1.134, 0.799),
            (-1.157, 0.805),
            (-1.176, 0.797),
            (-1.184, 0.776),
            (-1.183, 0.688),
            (-1.193, 0.574),
            (-1.196, 0.454),
            (-1.205, 0.401),
            (-1.204, 0.39),
            (-1.203, 0.374),
            (-1.204, 0.367),
        ]
        nx = 17
        for k, (y, h) in enumerate(path):
            for j in range(nx):
                t = j / (nx - 1)
                wave = 0.006 * sin(t * 21 + k * 0.16) + 0.0017 * cos(t * 31)
                cloth.append((3.765 + 0.222 * t, y + wave, h + (k / len(path)) ** 3 * 0.008 * sin(t * 13)))
        # One continuous mesh, including both sides of the rolled hem.
        first = len(deck_mesh.faces)
        faces = [(i, i + nx, i + nx + 1, i + 1) for i in range(len(cloth) - nx - 1) if i % nx != nx - 1]
        put(cloth, faces, fabric)
        for k in (8, 10):
            for j in range(nx - 1):
                deck_mesh.ids[first + k * (nx - 1) + j] = canvas_red
        smooth(first)
        jars_start = len(deck_mesh.verts)
        # Bronze galley rail, two proper gussets, independently lidded jars.
        box(4.381, -0.39, 1.533, 2.492, 0.335, 0.071, ash, 0.012)
        box(4.381, -0.572, 1.564, 2.478, 0.032, 0.061, collar, 0.005)
        for xx in [3.198, 4.52, 5.56]:
            box(xx, -0.293, 1.403, 0.054, 0.045, 0.246, brushed)
            beam((xx, -0.298, 1.278), (xx, -0.522, 1.497), 0.045, 0.039, pewter)
        for i in range(8):
            x = 3.29 + 0.273 * i
            # Maintain the same seeded sequence for the other rooms.
            scale = 0.72 + 0.57 * rand()
            rng.choice([plate, brass, iron, leather])
            z = 1.5685
            y = -0.428
            r = min(0.113, 0.092 * scale)
            h = 0.247 * scale
            m = (tin, varnish, copper, ivory, brushed, handle, porcelain, collar)[i]
            spin(
                (x, y, z),
                [
                    (0, 0.7 * r),
                    (0.013, 0.979 * r),
                    (0.029, r),
                    (0.84 * h, r),
                    (0.91 * h, 0.886 * r),
                    (0.98 * h, 0.791 * r),
                    (h, 0.773 * r),
                ],
                m,
                18,
            )
            spin(
                (x, y, z),
                [(h, 0.778 * r), (h + 0.007, r), (h + 0.035, r), (h + 0.039, 0.88 * r)],
                copper if i % 3 else pewter,
                18,
            )
            cyl(x, y, z + h + 0.046, r * 0.38, 0.016, handle, Z, 10)
            spin(
                (x, y, z),
                [(0.081, r * 1.022), (0.12, r * 1.022)],
                collar if i % 2 == 0 else linen,
                18,
                Z,
                False,
            )
            box(x, y - r - 0.003, z + 0.098, r * 0.782, 0.007, 0.016, basalt)
        density(jars_start, 2.36)
        sink()
        cooktop()
        box(4.217, -0.713, 1.04, 0.361, 0.324, 0.028, ash, 0.006, cut=0.023)
        box(4.217, -0.873, 1.041, 0.286, 0.003, 0.006, brass)
        teacup(4.183, -0.65, 1.055, -0.35, ceramic, rim_blue, 0.81)
        worklight(3.993, -0.721, 1.526, 0.873, power=4.3)
        worklight(4.315, -0.564, 2.187, 0.978, power=6.7)
        # A separate narrow optical strip reflects off the spun steel.
        area(4.349, -1.372, 1.665, 0.077, 3.7, "d4ecff", (4.927, -0.69, 1.234), 0.619)
        area(5.405, -0.666, 1.804, 0.174, 3.1, "e1efff", (4.935, -0.739, 1.264), 0.312)
        cone = bpy.data.lights.new("Shelf reading lamp", "SPOT")
        cone.energy = 3.4
        cone.shadow_soft_size = 0.023
        cone.spot_size = 0.738
        cone.spot_blend = 0.79
        cone.color = rgb("ffe4b0")[:3]
        source = bpy.data.objects.new("Shelf reading lamp", cone)
        scene.collection.objects.link(source)
        source.location = (4.091, -0.764, 1.483)
        source.rotation_euler = (
            (V((4.184, -0.631, 1.128)) - source.location).to_track_quat("-Z", "Y").to_euler()
        )

    def mess():
        table_begin = len(deck_mesh.verts)
        x, y = 4.747, -2.505
        w, d = 1.254, 0.782
        # Removable tray over walnut planks in a metal channel.
        box(x, y, 0.864, w, d, 0.072, heavy, 0.013, cut=0.039)
        box(x, y, 0.909, w - 0.031, d - 0.022, 0.032, collar, 0.006, cut=0.035)
        for j in range(4):
            box(x, y + 0.179 * (j - 1.5), 0.9345, w - 0.086, 0.176, 0.017, ash, 0.003)
        for sign in [-1, 1]:
            box(x, y + sign * (d / 2 - 0.014), 0.923, w - 0.068, 0.025, 0.032, brushed, 0.006)
            box(x + sign * (w / 2 - 0.024), y, 0.923, 0.042, d - 0.086, 0.044, brushed, 0.005)
            box(x, y + sign * 0.311, 0.789, w - 0.131, 0.059, 0.085, basalt, 0.006)
            box(x + sign * 0.508, y, 0.229, 0.046, d - 0.218, 0.044, pewter)
            for side in [-1, 1]:
                xx = x + 0.508 * sign
                yy = y + 0.282 * side
                box(xx, yy, 0.438, 0.072, 0.079, 0.775, iron, 0.009)
                box(xx, yy, 0.091, 0.114, 0.108, 0.069, basalt, 0.006)
                box(xx, yy, 0.762, 0.108, 0.104, 0.122, pewter, 0.009)
                box(xx, yy, 0.145, 0.081, 0.092, 0.028, collar)
                beam((xx, yy, 0.539), (xx - sign * 0.24, yy, 0.821), 0.052, 0.043, heavy)
                machine_screw(x + sign * 0.595, y + side * 0.329, 0.947, 0.016, copper)
                cyl(xx, yy - side * 0.059, 0.736, 0.012, 0.027, brushed, Y, 6)
        density(table_begin, 1.95)
        # Thin cork feet and tea rings, with differently oriented glazed cups.
        for xx, yy, a, glaze, tint, fill in [
            (4.37, -2.414, -2.61, ceramic, collar, 0.61),
            (4.642, -2.656, -0.55, ivory, rim_blue, 0.83),
            (5.074, -2.472, 0.11, ceramic, collar, 0.32),
        ]:
            cyl(xx, yy, 0.9465, 0.092, 0.007, leather, Z, 20)
            teacup(xx, yy, 0.95, a, glaze, tint, fill)
        flask(4.922, -2.255, 0.943)
        # A spoon rests between the tumbler and the closest setting.
        bulb(4.956, -2.757, 0.952, 0.037, 0.024, 0.007, tin, 12)
        rod((4.967, -2.754, 0.952), (5.128, -2.704, 0.953), 0.006, brushed)
        box(5.131, -2.704, 0.952, 0.059, 0.021, 0.009, tin, 0.002, 0.291)
        # Woven floor runner behind the clear service route to the collar.
        box(4.969, -2.545, 0.05, 1.691, 1.571, 0.012, floor_fabric, 0, cut=0.049)
        for side in [-1, 1]:
            for i in [0, 1, 2]:
                m = canvas_red if i != 1 else seams
                box(4.969, -2.545 + side * (0.709 - 0.038 * i), 0.057, 1.577 - 0.078 * i, 0.017, 0.003, m)
                box(4.969 + side * (0.784 - 0.039 * i), -2.545, 0.057, 0.017, 1.399 - 0.071 * i, 0.003, m)
        for j in range(9):
            for sign in [-1, 1]:
                box(
                    4.316 + j * 0.16,
                    -2.545 + 0.527 * sign,
                    0.059,
                    0.046,
                    0.046,
                    0.003,
                    canvas_red,
                    0,
                    pi / 4,
                )
        for xx, yy in [(4.636, -3.156), (5.526, -2.391)]:
            box(xx, yy, 0.452, 0.397, 0.343, 0.067, basalt, 0.014, cut=0.033)
            start = len(deck_mesh.faces)
            cushion(xx, yy, 0.508, 0.381, 0.333, 0.087, hide, 0.414)
            smooth(start)
            for side in [-1, 1]:
                for sign in [-1, 1]:
                    cx = xx + side * 0.145
                    cy = yy + sign * 0.125
                    box(cx, cy, 0.242, 0.043, 0.043, 0.361, pewter, 0.006)
                    box(cx, cy, 0.073, 0.055, 0.055, 0.027, handle)
                box(xx, yy + side * 0.125, 0.183, 0.26, 0.028, 0.036, collar)
                box(xx + side * 0.145, yy, 0.309, 0.027, 0.224, 0.024, iron)
        area(4.324, -2.829, 1.741, 0.472, 3.1, "ffdcad", (4.745, -2.478, 0.982), 0.171)

    def helm_chair():
        """Swivel bearing, cradle and padded back. Seat centre and thumb controls
        line up with the pilot's hands, hips and feet in the runtime rig."""
        x, y = 7.109, -2.298
        spin(
            (x, y, 0.042),
            [(0, 0.391), (0.033, 0.407), (0.052, 0.398), (0.073, 0.338), (0.091, 0.321)],
            basalt,
            36,
        )
        spin(
            (x, y, 0.133),
            [(0, 0.311), (0.016, 0.289), (0.021, 0.211), (0.055, 0.17), (0.063, 0.169)],
            brushed,
            26,
        )
        ring(x, y, 0.107, 0.351, 0.011, collar, 32)
        for i in range(12):
            a = tau * i / 12
            machine_screw(x + 0.323 * cos(a), y + 0.323 * sin(a), 0.134, 0.018, brushed)
        spin(
            (x, y, 0.193),
            [(0, 0.144), (0.038, 0.144), (0.055, 0.123), (0.193, 0.123), (0.21, 0.165)],
            tin,
            20,
        )
        for i in range(5):
            spin(
                (x, y, 0.204 + i * 0.021),
                [(0, 0.141), (0.009, 0.149), (0.018, 0.142)],
                gasket,
                20,
                Z,
                False,
            )
        box(x, y, 0.403, 0.58, 0.617, 0.079, iron, 0.014, cut=0.073)
        box(x, y, 0.469, 0.767, 0.727, 0.073, basalt, 0.018, cut=0.079)
        first = len(deck_mesh.faces)
        cushion(x + 0.017, y, 0.524, 0.69, 0.659, 0.114, hide, 0.43)
        smooth(first)
        # Moulded bucket shell, narrower at shoulder height and inclined aft.
        rings = []
        for h, xx, width, depth in [
            (0.497, 6.813, 0.624, 0.143),
            (0.551, 6.787, 0.707, 0.182),
            (0.706, 6.762, 0.734, 0.181),
            (1.074, 6.743, 0.733, 0.153),
            (1.324, 6.719, 0.645, 0.127),
            (1.408, 6.711, 0.567, 0.122),
            (1.433, 6.711, 0.471, 0.107),
        ]:
            rings.append(round_rim(xx, y, depth, width, 0.041, h, 2))
        first = len(deck_mesh.faces)
        loft(rings, basalt)
        smooth(first + 2)
        for j in range(4):
            xx = 6.886 - 0.024 * j
            hh = 0.669 + j * 0.203
            begin = len(deck_mesh.faces)
            cushion(xx, y, hh, 0.109, 0.638 - j * 0.022, 0.205, hide, 0.49)
            smooth(begin)
            tube(
                [(xx + 0.038, y - 0.227, hh - 0.076), (xx + 0.041, y + 0.227, hh - 0.076)], 0.0065, seams, 6
            )
        # The back is visible from astern. Double stitched trim around three
        # separate leather inserts and brushed side rails conceal the hinge.
        for j in range(3):
            xx = 6.666 - j * 0.018
            hh = 0.716 + j * 0.243
            width = 0.554 - j * 0.043
            first = len(deck_mesh.faces)
            cushion(xx, y, hh, 0.079, width, 0.243, hide_dark if j == 1 else hide, 0.443)
            smooth(first)
            tube(
                [
                    (xx - 0.038, y + a, hh + b)
                    for a, b in [
                        (-width * 0.348, 0.085),
                        (-width * 0.351, -0.059),
                        (-width * 0.333, -0.076),
                        (-width * 0.298, -0.082),
                        (0, -0.083),
                        (width * 0.298, -0.082),
                        (width * 0.333, -0.076),
                        (width * 0.351, -0.059),
                        (width * 0.348, 0.085),
                    ]
                ],
                0.006,
                seams,
                6,
            )
        for s in [-1, 1]:
            tube(
                [
                    (6.679, y + s * 0.292, 0.513),
                    (6.649, y + s * 0.321, 0.612),
                    (6.628, y + s * 0.327, 0.788),
                    (6.609, y + s * 0.31, 1.144),
                    (6.595, y + s * 0.27, 1.305),
                    (6.617, y + s * 0.205, 1.394),
                ],
                0.021,
                collar,
                8,
            )
            cyl(6.703, y + s * 0.135, 1.414, 0.019, 0.268, tin, Z, 10)
        box(6.665, y, 1.544, 0.135, 0.518, 0.222, basalt, 0.029, cut=0.044)
        first = len(deck_mesh.faces)
        cushion(6.753, y, 1.547, 0.14, 0.483, 0.206, hide, 0.576)
        smooth(first)
        box(6.591, y, 1.544, 0.021, 0.301, 0.093, pewter, 0.006, cut=0.013)
        for off in [-0.127, 0.127]:
            cyl(6.579, y + off, 1.544, 0.011, 0.01, tin, X, 8)
        for i in range(3):
            box(6.578, y - 0.027 + i * 0.027, 1.543, 0.009, 0.009, 0.058, copper)
        for sign in [-1, 1]:
            yy = y + sign * 0.382
            box(7.057, yy, 0.774, 0.532, 0.101, 0.067, brushed, 0.011)
            first = len(deck_mesh.faces)
            cushion(7.073, yy, 0.829, 0.501, 0.114, 0.066, hide_dark, 0.511)
            smooth(first)
            beam((7.031, yy, 0.449), (6.811, yy, 0.795), 0.056, 0.058, collar)
            beam((7.215, yy, 0.479), (7.134, yy, 0.741), 0.047, 0.054, iron)
            for k in [-1, 1]:
                cyl(7.056 + 0.205 * k, yy + sign * 0.057, 0.771, 0.014, 0.022, tin, Y, 8)
            spin(
                (6.745, yy, 1.094),
                [(-0.049, 0.087), (-0.042, 0.11), (0.011, 0.117), (0.054, 0.096)],
                pewter,
                24,
                (0, sign, 0),
            )
            spin(
                (6.745, yy + sign * 0.055, 1.094),
                [(0, 0.088), (0.024, 0.088), (0.03, 0.075)],
                copper,
                24,
                (0, sign, 0),
            )
            cyl(6.745, yy + sign * 0.091, 1.094, 0.062, 0.017, black, Y, 18)
            cyl(6.745, yy + sign * 0.102, 1.094, 0.034, 0.012, tin, Y, 8)
            for k in range(6):
                a = tau * k / 6
                cyl(
                    6.745 + cos(a) * 0.076,
                    yy + sign * 0.083,
                    1.094 + sin(a) * 0.076,
                    0.009,
                    0.012,
                    chrome,
                    Y,
                    6,
                )
        area(6.163, -2.934, 2.216, 0.396, 3.657, "ffc081", (6.651, -2.304, 1.105), 0.284)

    def workstation():
        for n in [-1, 0, 1]:
            x, y, a = 8.181 - 0.301 * abs(n), -2.304 + n * 1.126, -pi * 0.5 + 0.474 * n

            def at(u, v):
                return local(x, y, a, u, v)

            def tile(u, v, h, w, d, t, m, b=0):
                box(*at(u, v), h, w, d, t, m, b, a)

            def plate_at(h, length, thickness, m):
                # Tapered sides prevent an overlap where the left and
                # right instrument shelves meet the central keyboard.
                w = 0.545
                rear = w + length * 0.093
                front = w - length * 0.157
                left = -front if n != -1 else -w
                right = front if n != 1 else w
                back_left = -rear if n != -1 else -w
                back_right = rear if n != 1 else w
                prism(
                    [
                        at(left, -length * 0.5),
                        at(right, -length * 0.5),
                        at(back_right, length * 0.5),
                        at(back_left, length * 0.5),
                    ],
                    h,
                    thickness,
                    m,
                )

            tile(0, 0.131, 0.487, 0.913, 0.649, 0.882, heavy, 0.023)
            tile(0, -0.203, 0.472, 0.761, 0.047, 0.709, iron, 0.01)
            for i in range(6):
                tile(0, -0.231, 0.591 + 0.047 * i, 0.576, 0.018, 0.024, gasket)
            for ss in [-1, 1]:
                tile(ss * 0.391, -0.184, 0.579, 0.063, 0.129, 0.784, pewter, 0.009)
            plate_at(0.938, 1.071, 0.097, basalt)
            plate_at(0.992, 1.049, 0.026, pewter)
            # Runtime screen faces are inserted at v=.107, z=1.397.
            tile(0, 0.286, 1.385, 1.102, 0.231, 0.776, basalt, 0.021)
            tile(0, 0.151, 1.397, 1.021, 0.071, 0.629, port, 0.012)
            for side in [-1, 1]:
                tile(side * 0.528, 0.123, 1.397, 0.054, 0.071, 0.668, brushed, 0.007)
                tile(0, 0.122, 1.397 + side * 0.328, 1.01, 0.068, 0.044, iron, 0.007)
                tile(side * 0.491, 0.078, 1.088, 0.058, 0.034, 0.034, diode)
            tile(0, -0.228, 1.017, 0.808, 0.425, 0.036, black, 0.006)
            for i in range(9):
                for j in range(3):
                    u = (i - 4) * 0.081
                    v = -0.366 + j * 0.104
                    lit = rand() >= 0.827
                    tile(u, v, 1.049, 0.071, 0.076, 0.031, brushed if lit else iron, 0.005)
                    tile(u, v - 0.012, 1.066, 0.032, 0.011, 0.004, diode if lit else linen)
            for sign in [-1, 1]:
                xx, yy = at(0.393 * sign, -0.036)
                cyl(xx, yy, 1.021, 0.043, 0.029, brushed, Z, 12)
                cyl(xx, yy, 1.058, 0.034, 0.051, handle, Z, 12)
                tile(sign * 0.393, -0.024, 1.085, 0.008, 0.024, 0.004, ivory)
            for i in range(7):
                tile((i - 3) * 0.073, -0.049, 1.008, 0.047, 0.018, 0.008, diode if i == 4 else collar)
            tile(0, -0.524, 0.961, 0.712, 0.031, 0.014, copper)
            lamp(7.756 - 0.183 * abs(n), -2.3 + n * 1.202, 1.46, "ffc676", 2.48, 0.28)
        worklight(6.447, -0.398, 2.162, 0.635, power=9.99)

    def rack():
        # Four fittings on an actual bracket. Handle collars and small
        # individual silhouettes distinguish pliers, wrenches and drivers.
        box(6.241, -0.327, 1.466, 0.867, 0.167, 0.842, basalt, 0.016, cut=0.023)
        box(6.241, -0.414, 1.453, 0.809, 0.044, 0.733, iron)
        for n in range(4):
            box(6.241, -0.441, 1.186 + n * 0.171, 0.757, 0.018, 0.012, black)
        for sign in [-1, 1]:
            for h in [1.107, 1.813]:
                cyl(6.241 + 0.38 * sign, -0.451, h, 0.017, 0.026, tin, Y, 6)
        for j in range(5):
            xx = 5.934 + j * 0.162
            box(xx, -0.458, 1.631, 0.107, 0.089, 0.076, collar, 0.009)
            cyl(xx, -0.539, 1.392, 0.029, 0.306, hide_dark, Z, 10)
            for h in [1.226, 1.546]:
                cyl(xx, -0.539, h, 0.036, 0.026, copper, Z, 12)
            cyl(xx, -0.539, 1.636, 0.019, 0.18, tin, Z, 10)
            if j in [0, 2]:
                for ss in [-1, 1]:
                    beam((xx, -0.539, 1.718), (xx + ss * 0.042, -0.539, 1.771), 0.028, 0.026, brushed)
                    box(xx + ss * 0.042, -0.539, 1.787, 0.025, 0.031, 0.051, brushed)
            elif j == 4:
                box(xx, -0.539, 1.744, 0.133, 0.061, 0.071, tin, 0.009)
            else:
                box(xx, -0.539, 1.751, 0.057 if j == 1 else 0.026, 0.032, 0.078, tin)

    def service_hatch():
        x, y = 3.411, -2.701
        # A dropped tray and bolted, machined frame around five independent
        # pipes. The repair probe reaches the central line at 3.29, -2.68.
        box(x, y, 0.05, 1.391, 1.173, 0.025, gasket, 0.005, cut=0.058)
        for ss in [-1, 1]:
            xx = x + ss * 0.646
            yy = y + ss * 0.562
            box(xx, y, 0.111, 0.083, 1.062, 0.127, brushed, 0.009)
            box(x, yy, 0.111, 1.359, 0.072, 0.127, brushed, 0.01, cut=0.021)
            box(xx, y, 0.177, 0.036, 0.942, 0.014, basalt)
            for j in range(6):
                px = x + (j - 2.5) * 0.206
                machine_screw(px, yy, 0.178, 0.022, tin)
            for j in range(5):
                machine_screw(xx, y + (j - 2) * 0.182, 0.187, 0.011, copper)
            for k in [-1, 1]:
                box(xx, y + k * 0.526, 0.14, 0.088, 0.078, 0.102, pewter, 0.012)
                machine_screw(xx, y + k * 0.526, 0.195, 0.019, polished)
        for j in range(5):
            py = -2.321 - 0.18 * j
            finish = (pewter, copper, tin, copper, brushed)[j]
            spin((x, py, 0.107), [(-0.6, 0.043), (0.6, 0.043)], finish, 16, X)
            for ss in [-1, 1]:
                spin(
                    (x + 0.533 * ss, py, 0.107),
                    [(-0.077, 0.049), (-0.05, 0.061), (0.058, 0.061), (0.08, 0.046)],
                    basalt,
                    12,
                    X,
                )
                cyl(x + 0.568 * ss, py, 0.107, 0.067, 0.036, brushed, X, 8)
                cyl(x + 0.506 * ss, py, 0.107, 0.063, 0.015, collar, X, 14)
            for sign in [-1, 1]:
                cyl(x + 0.359 * sign, py, 0.107, 0.048, 0.028, iron, X, 12)
                cyl(x + 0.359 * sign, py, 0.107, 0.049, 0.009, brushed, X, 12)
        for ss in [-1, 1]:
            xx = x + ss * 0.413
            box(xx, y, 0.17, 0.046, 0.856, 0.023, collar, 0.004)
            for k in range(3):
                machine_screw(xx, y + (k - 1) * 0.342, 0.186, 0.011)
        # De-energised supply line with a strain relief, ceramic plug and
        # retention straps. The loop follows a shallow spiral clear of the aisle.
        path = []
        for j in range(115):
            r = 0.173 + j * 0.00159
            a = tau * j / 36 - 0.443
            path.append(V((1.623 + r * cos(a), -3.963 + r * sin(a), 0.068 + 0.002 * sin(a * 2))))
        tube(path, 0.0225, cord, 8)
        for end, prev in [(path[-1], path[-2]), (path[0], path[1])]:
            axis = (end - prev).normalized()
            spin(
                end,
                [
                    (-0.024, 0.029),
                    (-0.012, 0.027),
                    (0.019, 0.044),
                    (0.088, 0.044),
                    (0.092, 0.033),
                    (0.122, 0.033),
                ],
                brushed,
                12,
                axis,
            )
            cyl(*(end + axis * 0.04), 0.046, 0.021, copper, axis, 12)
            cyl(*(end + axis * 0.123), 0.029, 0.009, handle, axis, 12)
        for j in range(3):
            a = tau * j / 3 + 1.72
            xx = 1.623 + 0.251 * cos(a)
            yy = -3.963 + 0.251 * sin(a)
            box(xx, yy, 0.093, 0.208, 0.046, 0.023, collar, 0.004, a)
            machine_screw(xx, yy, 0.108, 0.012, iron)

        # The released deck cover rests beyond the threshold. Its true
        # extents allow the adjacent stool to stand independently.
        x, y, a = 3.919, -3.942, 0.084

        def piece(u, v, h, w, d, t, mat, b=0, k=0):
            box(*local(x, y, a, u, v), h, w, d, t, mat, b, a, cut=k)

        piece(0, 0, 0.084, 1.362, 0.923, 0.084, basalt, 0.012, 0.088)
        piece(0, 0, 0.139, 1.337, 0.907, 0.034, brushed, 0.007, 0.087)
        piece(0, 0, 0.16, 1.228, 0.818, 0.017, gasket, 0.003, 0.068)
        piece(0, 0, 0.177, 1.188, 0.793, 0.024, iron, 0.006, 0.058)
        for i in [-1, 1]:
            for j in [-1, 1]:
                u = i * 0.468
                v = j * 0.252
                piece(u, v, 0.194, 0.186, 0.124, 0.017, basalt, 0.004, 0.022)
                piece(u, v, 0.207, 0.138, 0.078, 0.017, black, 0.003, 0.014)
                for side in [-1, 1]:
                    piece(u + 0.059 * side, v, 0.222, 0.024, 0.055, 0.036, collar, 0.004)
                rod(
                    (*local(x, y, a, u - 0.064, v), 0.244),
                    (*local(x, y, a, u + 0.064, v), 0.244),
                    0.012,
                    tin,
                )
                machine_screw(*local(x, y, a, u + 0.117 * i, v + 0.077 * j), 0.196, 0.021, copper)
            for n in [-1, 0, 1]:
                piece(i * 0.396, 0.062 * n, 0.196, 0.217, 0.023, 0.017, heavy)
        # Elongated socket wrench and a precision screwdriver on an anti-slip mat.
        piece(0, 0, 0.194, 0.529, 0.533, 0.012, hide_dark, 0.002, 0.044)
        for j in [-1, 1]:
            piece(0, 0.231 * j, 0.203, 0.412, 0.011, 0.006, seams)

        def toolpos(u, v, h):
            return (*local(x, y, a, u, v), h)

        t0 = toolpos(-0.139, 0.105, 0.221)
        t1 = toolpos(0.127, 0.052, 0.221)
        rod(t0, t1, 0.021, brushed)
        for p in [t0, t1]:
            cyl(*p, 0.044, 0.034, tin, Z, 10)
            cyl(*(V(p) + V((0, 0, 0.021))), 0.026, 0.009, black, Z, 6)
        rod(toolpos(-0.185, -0.117, 0.221), toolpos(0.19, -0.076, 0.221), 0.009, tin)
        rod(toolpos(-0.186, -0.117, 0.222), toolpos(-0.047, -0.102, 0.222), 0.023, copper, 12)
        for i in range(4):
            u = -0.17 + i * 0.031
            rod(
                toolpos(u, -0.096 + u * 0.1, 0.222),
                toolpos(u + 0.011, -0.095 + u * 0.1, 0.222),
                0.025,
                handle,
                10,
            )
        area(3.47, -3.794, 1.831, 0.576, 7.92, "ffd494", (3.397, -2.957, 0.077), 0.149)

    use(1, -12)
    with furnishing(2, "pilot-table", (4.747, -2.505), ("tea", "break")):
        mess()
    use(1, -11)
    pantry()
    use(1)
    begin = len(deck_mesh.verts)
    with furnishing(1, "pilot-seat", (7.109, -2.298), ("helm",)):
        helm_chair()
    density(begin, 1.84)
    begin = len(deck_mesh.verts)
    workstation()
    rack()
    density(begin, 1.54)
    begin = len(deck_mesh.verts)
    service_hatch()
    density(begin, 1.622)
    area(4.392, -2.522, 2.871, 2.194, 46, "ffc58a", (4.349, -2.613, 0.537), 1.116, deck_only=True)
    area(7.198, -2.62, 2.323, 1.427, 32, "ffb56f", (7.235, -2.37, 0.171), 1.136)
    lamp(2.18, -1.901, 1.861, "ffa957", 17, 0.372)


pilot_interior()
