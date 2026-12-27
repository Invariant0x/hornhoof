"""Additive exhaust and the orbital light environment, excluded from the asset."""

import bpy


def math_node(tree, op, *args):
    n = tree.nodes.new("ShaderNodeMath")
    n.operation = op
    for i, a in enumerate(args):
        if hasattr(a, "is_output"):
            tree.links.new(a, n.inputs[i])
        else:
            n.inputs[i].default_value = a
    return n.outputs[0]


def night(tree, sky, rays, color):
    def calc(op, *args):
        return math_node(tree, op, *args)

    link = tree.links.new
    # Transmission rays through the bridge glazing see exactly the camera's sky.
    see = calc("MAXIMUM", rays.outputs["Is Camera Ray"], rays.outputs["Is Transmission Ray"])
    link(see, color.inputs[0])
    coord = tree.nodes.new("ShaderNodeTexCoord")
    normal = coord.outputs["Generated"]

    def stars(scale, width, energy):
        n = tree.nodes.new("ShaderNodeTexVoronoi")
        n.feature = "F1"
        n.distance = "EUCLIDEAN"
        link(normal, n.inputs["Vector"])
        n.inputs["Scale"].default_value = scale
        dot = calc("MAXIMUM", 0, calc("SUBTRACT", 1.0, calc("DIVIDE", n.outputs[0], width)))
        return calc("MULTIPLY", energy, calc("POWER", dot, 2.7))

    speck = calc("ADD", stars(424, 0.086, 5.5), calc("ADD", stars(202, 0.083, 5.2), stars(78, 0.060, 15.0)))
    stars_color = tree.nodes.new("ShaderNodeVectorMath")
    stars_color.operation = "SCALE"
    stars_color.inputs[0].default_value = (0.68, 0.805, 1.0)
    link(speck, stars_color.inputs["Scale"])
    nebula = tree.nodes.new("ShaderNodeVectorMath")
    nebula.operation = "MULTIPLY_ADD"
    link(sky.outputs[0], nebula.inputs[0])
    nebula.inputs[1].default_value = (0.49, 0.54, 0.80)
    link(stars_color.outputs[0], nebula.inputs[2])
    link(nebula.outputs[0], color.inputs[2])


def exhaust():
    # A true radial medium along each bell axis, always clear of the central hatch.
    for side in (-1, 1):
        mat = bpy.data.materials.new("Argon column")
        mat.use_nodes = True
        graph = mat.node_tree
        graph.nodes.clear()
        node = graph.nodes.new
        connect = graph.links.new
        out = node("ShaderNodeOutputMaterial")
        v = node("ShaderNodeVolumePrincipled")
        v.inputs["Density"].default_value = 0.001
        v.inputs["Emission Color"].default_value = (0.023, 0.26, 1.0, 1.0)
        connect(v.outputs[0], out.inputs["Volume"])
        pos = node("ShaderNodeNewGeometry")
        xyz = node("ShaderNodeSeparateXYZ")
        connect(pos.outputs["Position"], xyz.inputs[0])

        def calc(op, *args):
            return math_node(graph, op, *args)

        x = calc("SUBTRACT", xyz.outputs[0], side * 1.69)
        z = calc("SUBTRACT", xyz.outputs[2], 0.51)
        d = calc("MAXIMUM", 0.0, calc("SUBTRACT", -7.80, xyz.outputs[1]))
        r2 = calc("ADD", calc("MULTIPLY", x, x), calc("MULTIPLY", z, z))

        def falloff(width, life):
            width2 = calc("ADD", width * width, calc("MULTIPLY", 0.027, d))
            exponent = calc("ADD", calc("DIVIDE", r2, width2), calc("MULTIPLY", d, life))
            return calc("EXPONENT", calc("MULTIPLY", -1.0, exponent))

        tail = calc("MULTIPLY", 2.8, falloff(0.235, 1.87))
        core = calc("MULTIPLY", 42.0, falloff(0.10, 3.6))
        connect(calc("ADD", tail, core), v.inputs["Emission Strength"])
        bpy.ops.mesh.primitive_cube_add(size=1, location=(1.69 * side, -9.43, 0.51))
        obj = bpy.context.object
        obj.name = "Vacuum jet"
        obj["assembly"] = "Plume"
        obj.dimensions = (1.72, 3.26, 1.72)
        obj.data.materials.append(mat)


def planet(shot):
    """The distant limb is a lit sphere behind the vessel, never part of the GLB."""
    from mathutils import Vector

    eye = Vector(shot.eye)
    target = Vector(shot.target)
    pose = (target - eye).to_track_quat("-Z", "Y")
    stride = shot.width * 4.0
    centre = eye + 4.0 * (target - eye) + pose @ Vector((-0.83 * stride, 1.52 * stride, 0.0))
    bpy.ops.mesh.primitive_uv_sphere_add(segments=256, ring_count=128, radius=0.865 * stride, location=centre)
    sphere = bpy.context.object
    sphere.name = "Terminator"
    sphere["assembly"] = "Sky"
    sphere.visible_shadow = False
    sphere.visible_diffuse = False
    sphere.visible_glossy = False
    bpy.ops.object.shade_smooth()
    mat = bpy.data.materials.new("Evening limb")
    mat.use_nodes = True
    graph = mat.node_tree
    graph.nodes.clear()
    node = graph.nodes.new
    connect = graph.links.new
    out = node("ShaderNodeOutputMaterial")
    emitter = node("ShaderNodeEmission")
    connect(emitter.outputs[0], out.inputs[0])
    coord = node("ShaderNodeTexCoord")
    noise = node("ShaderNodeTexNoise")
    connect(coord.outputs["Generated"], noise.inputs["Vector"])
    noise.inputs["Scale"].default_value = 85.0
    noise.inputs["Detail"].default_value = 11.0
    noise.inputs["Roughness"].default_value = 0.66
    noise.inputs["Distortion"].default_value = 0.23
    rough = node("ShaderNodeValToRGB")
    connect(noise.outputs[0], rough.inputs[0])
    lo, hi = rough.color_ramp.elements
    lo.position = 0.459
    lo.color = (0.01, 0.012, 0.027, 1.0)
    hi.position = 0.57
    hi.color = (0.25, 0.076, 0.027, 1.0)
    view = node("ShaderNodeLayerWeight")

    def math(op, *args):
        return math_node(graph, op, *args)

    band = math("POWER", view.outputs["Facing"], 5.25)
    mix = node("ShaderNodeMixRGB")
    connect(math("MULTIPLY", band, 3.5), mix.inputs[0])
    connect(rough.outputs[0], mix.inputs[1])
    mix.inputs[2].default_value = (0.086, 0.135, 0.38, 1.0)
    connect(mix.outputs[0], emitter.inputs[0])
    power = math("ADD", 0.25, math("MULTIPLY", 3.59, math("POWER", view.outputs["Facing"], 3.1)))
    connect(power, emitter.inputs[1])
    sphere.data.materials.append(mat)
