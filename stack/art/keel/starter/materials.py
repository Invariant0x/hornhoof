"""Hull coatings, matte work surfaces and navigation lamps, in linear light."""

import bpy


def linear(c):
    if not isinstance(c, str):
        return tuple(c[:3])
    c = c.strip("#")
    srgb = [int(c[i : i + 2], 16) / 255 for i in (0, 2, 4)]
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in srgb)


FINISHES = {
    "armor": ("465362", 0.69, 0.42, 0, "paint"),
    "panel": ("66717B", 0.71, 0.38),
    "steel": ("91A1AE", 0.80, 0.33),
    "nickel": ("CBD3D6", 0.88, 0.26),
    "basalt": ("283039", 0.32, 0.55),
    "black": ("101820", 0.21, 0.58),
    "rubber": ("171C21", 0.02, 0.67, 0, "rubber"),
    "copper": ("AC623A", 0.78, 0.30),
    "brass": ("C08A4C", 0.76, 0.31),
    "paint": ("C56B21", 0.33, 0.44, 0, "paint"),
    "ivory": ("D5D0B9", 0.24, 0.36, 0, "paint"),
    "red": ("9A4A35", 0.31, 0.49, 0, "paint"),
    "stripe": ("E7A12F", 0.24, 0.4, 0, "paint"),
    "glass": ("5C8497", 0.16, 0.112, 0, "glass"),
    "tealglass": ("61C6D0", 0.09, 0.123, 0, "glass"),
    "screen": ("0B1922", 0.18, 0.28, 0.29),
    "amber": ("FF851D", 0.1, 0.3, 6.5),
    "lamp": ("FFB052", 0.04, 0.25, 12.6),
    "cyan": ("92DCE6", 0.12, 0.26, 2.25),
    "plasma": ("79CCFF", 0.06, 0.25, 9.0),
    "danger": ("F74818", 0.08, 0.35, 3.1),
    "ink": ("E6DBBF", 0.17, 0.49),
    "leather": ("64594A", 0.02, 0.60, 0, "leather"),
    "canvas": ("686554", 0.01, 0.86, 0, "fabric"),
}


class Palette:
    def __init__(self, detail=True):
        self.materials = {}
        self.defs = {}
        self.detail = detail
        for name, args in FINISHES.items():
            self.define(name, *args)

    def define(self, name, color, metal=0.5, rough=0.4, glow=0, kind="metal"):
        self.defs[name] = (linear(color), metal, rough, glow, kind)
        return name

    def __getitem__(self, key):
        if key not in self.materials:
            col, m, r, g, kind = self.defs[key]
            material = bpy.data.materials.new(key)
            material.use_nodes = True
            material["finish"] = kind
            material.diffuse_color = (*col, 1)
            material.metallic = m
            material.roughness = r
            bs = material.node_tree.nodes.get("Principled BSDF")
            bs.inputs["Base Color"].default_value = (*col, 1)
            bs.inputs["Metallic"].default_value = m
            bs.inputs["Roughness"].default_value = r
            if kind == "glass":
                bs.inputs["Transmission Weight"].default_value = 0.94
                bs.inputs["IOR"].default_value = 1.43
                bs.inputs["Roughness"].default_value = 0.032
                trans = material.node_tree.nodes.new("ShaderNodeBsdfTransparent")
                trans.inputs["Color"].default_value = (0.8, 0.91, 1.0, 1.0)
                mix = material.node_tree.nodes.new("ShaderNodeMixShader")
                mix.inputs[0].default_value = 0.39 if key == "glass" else 0.52
                material.node_tree.links.new(trans.outputs[0], mix.inputs[1])
                material.node_tree.links.new(bs.outputs[0], mix.inputs[2])
                material.node_tree.links.new(
                    mix.outputs[0], material.node_tree.nodes.get("Material Output").inputs["Surface"]
                )
                bs.inputs["Metallic"].default_value = 0
                bs.inputs["Base Color"].default_value = (*[0.75 + 0.25 * c for c in col], 1.0)
            elif g > 0:
                bs.inputs["Emission Color"].default_value = (*col, 1)
                bs.inputs["Emission Strength"].default_value = g
            elif self.detail:
                texture(material, bs, key, col, r, kind)
            self.materials[key] = material
        return self.materials[key]


def texture(material, bs, key, col, r, kind):
    tree = material.node_tree
    link = tree.links.new

    def node(name, x, y):
        v = tree.nodes.new("ShaderNode" + name)
        v.location = (x, y)
        return v

    p = node("NewGeometry", -1380, 200)

    def noise(size, detail, y):
        n = node("TexNoise", -1110, y)
        link(p.outputs["Position"], n.inputs["Vector"])
        n.inputs["Scale"].default_value = size
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = 0.621
        return n.outputs[0]

    def remap(v, low, high, y, x=-595):
        n = node("MapRange", x, y)
        link(v, n.inputs[0])
        n.inputs["From Min"].default_value = 0.24
        n.inputs["From Max"].default_value = 0.75
        n.inputs["To Min"].default_value = low
        n.inputs["To Max"].default_value = high
        return n.outputs[0]

    def mixed(fac, a, b, x, y):
        n = node("MixRGB", x, y)
        for i, v in enumerate((fac, a, b)):
            if hasattr(v, "is_output"):
                link(v, n.inputs[i])
            elif i:
                n.inputs[i].default_value = (*v, 1)
            else:
                n.inputs[i].default_value = v
        return n.outputs[0]

    fabric = kind in {"fabric", "leather"}
    mottling = noise(3.9, 6, 370)
    grain = noise(285 if fabric else 192, 3, -330)
    tint = mixed(
        remap(mottling, 0.0, 1.0, 550, -866), [c * 0.50 for c in col], [c * 1.35 for c in col], -573, 500
    )
    if kind in {"metal", "paint"}:
        mask = node("Math", -878, 850)
        mask.operation = "MULTIPLY_ADD"
        link(p.outputs["Pointiness"], mask.inputs[0])
        mask.inputs[1].default_value = 9.0
        mask.inputs[2].default_value = -4.49
        mask.use_clamp = True
        scar = node("Math", -630, 850)
        scar.operation = "MULTIPLY"
        link(mask.outputs[0], scar.inputs[0])
        link(remap(grain, 0.0, 0.76, 127, -854), scar.inputs[1])
        tint = mixed(
            scar.outputs[0],
            tint,
            [0.17, 0.17, 0.155] if kind == "paint" else [c * 1.65 for c in col],
            -255,
            500,
        )
    rolled = kind in {"metal", "paint"}
    if rolled:
        from surface import feed

        normal, roughness, wear = feed(tree, node)
        pigment = node("MixRGB", -42, 531)
        pigment.blend_type = "MULTIPLY"
        pigment.inputs[0].default_value = 0.72
        link(tint, pigment.inputs[1])
        link(remap(wear, 0.58, 1.43, 10, -452), pigment.inputs[2])
        tint = pigment.outputs[0]
    if key == "desk":
        tex = node("TexCoord", -1470, -1500)
        # A satin writing board catches the desk lamp in fine scuffs
        # running down its long axis. Keep the noise in the same UVs.
        brush = node("TexWave", -1120, -1320)
        brush.bands_direction = "X"
        brush.inputs["Scale"].default_value = 86.0
        brush.inputs["Distortion"].default_value = 2.3
        brush.inputs["Detail"].default_value = 6.0
        brush.inputs["Detail Scale"].default_value = 1.5
        link(tex.outputs["UV"], brush.inputs["Vector"])
        signal = remap(brush.outputs["Fac"], 0.89, 1.035, -1222, -750)
        tint = mixed(1.0, tint, signal, 36, -551)
        tint.node.blend_type = "MULTIPLY"
    link(tint, bs.inputs["Base Color"])
    rn = node("MixRGB", -590, -107)
    rn.inputs[0].default_value = 0.45
    link(mottling, rn.inputs[1])
    link(grain, rn.inputs[2])
    signal = rn.outputs[0]
    if rolled:
        signal = mixed(0.43, signal, remap(roughness, -0.38, 0.95, -663, -811), -367, -596)
    link(remap(signal, max(0.08, r - 0.23), min(0.97, r + 0.23), -195, -80), bs.inputs["Roughness"])
    bump = node("Bump", -149, -331)
    bump.inputs["Strength"].default_value = 0.34 if fabric else 0.21
    bump.inputs["Distance"].default_value = 0.0016 if fabric else 0.00072
    if rolled:
        link(normal, bump.inputs["Normal"])
    if kind == "fabric":
        bs.inputs["Sheen Weight"].default_value = 0.42
        bs.inputs["Sheen Roughness"].default_value = 0.73
        threads = []
        for i, axis in enumerate(["X", "Z"]):
            weave = node("TexWave", -1230, -772 - 416 * i)
            weave.bands_direction = axis
            weave.inputs["Scale"].default_value = 277
            weave.inputs["Distortion"].default_value = 1.8
            link(p.outputs["Position"], weave.inputs["Vector"])
            threads.append(weave.outputs[0])
        grain = mixed(0.55, grain, mixed(0.5, *threads, -870, -818), -540, -752)
    link(grain, bump.inputs["Height"])
    link(bump.outputs[0], bs.inputs["Normal"])
