"""Removable overhead assembly. Its gasket sits on the z=2.55 seat lands."""

from shell_bow import ROOF_RIM
from shell_parts import DOWN, SIDES, TOP, band, bolt, elbows, halfplane, loft, rectangle, rim, stripe


def lid(k):
    # A single shell over all three bulkheads, with a perimeter compression
    # gasket. No crossbeam is left hanging in an opening when the lid lifts.
    band(k, .012, .216, TOP, TOP+.047, "rubber", .004, ROOF_RIM)
    section = ((.296, 2.661), (.218, 2.574), (.018, 2.574),
               (-.032, 2.632), (.105, 2.735), (.272, 2.767))
    loft(k, [[(x, y, z) for x, y in rim(d, ROOF_RIM)] for d, z in section], "hull_iron", .011)
    band(k, .063, .189, 2.676, 2.759, "armor", .009, ROOF_RIM)
    band(k, .113, .137, 2.753, 2.766, "panel", outline=ROOF_RIM)
    headliner(k)


def overhead_return(k, x, y):
    k.box((x, y, 2.61), (.419, .748, .073), "hull_land", .007, cut=.073, segments=1)
    k.box((x, y, 2.574), (.356, .657, .021), "rubber", cut=.051)
    for j in range(8):
        k.box((x, y+(j-3.5)*.073, 2.565), (.308, .032, .023), "panel",
              .004, rot=(.17, 0, 0), segments=1)


def headliner(k):
    """Transverse ribs, return-air plenum and recessed cable runs.

    All projections fit inside the rebated lid, above the docking headers.
    """
    joints = (-5.353, -3.14, -1.19, 1.18, 3.69)
    for y in joints:
        k.box((0, y, 2.609), (4.321, .117, .098), "panel", .009, cut=.044, segments=1)
        k.box((0, y, 2.563), (4.088, .052, .022), "hull_iron", .004, segments=1)
        for side in SIDES:
            k.box((side*.986, y, 2.602), (.178, .177, .102), "hull_land", .007, cut=.022, segments=1)
            bolt(k, (side*1.516, y, 2.564), DOWN, .025)
    for side in SIDES:
        x = 1.265*side
        k.box((side*.33, -.821, 2.625), (.137, 9.106, .114), "hull_land", .011, segments=1)
        k.rod((side*.207, -5.356, 2.608), (side*.207, 3.705, 2.608), .035, "copper")
        for j, (a,b) in enumerate(zip(joints, joints[1:])):
            y = (a+b)/2
            k.box((.966*side, y, 2.636), (1.784, b-a-.108, .063), "armor", .007, cut=.063, segments=1)
            k.box((x, y, 2.595), (.223, b-a-.293, .079), "basalt", .008, cut=.042, segments=1)
            k.box((x, y, 2.559), (.068, b-a-.55, .018), "lamp", cut=.023)
            for sign in SIDES:
                k.box((side*.226, y+sign*.389, 2.588), (.204, .067, .055), "panel", .006, segments=1)
                k.box((x, y+sign*((b-a)/2-.208), 2.58), (.249, .062, .058), "hull_land", .006, segments=1)
            if j in (1, 3):
                overhead_return(k, .684*side, y)
            else:
                k.box((.699*side, y, 2.609), (.322, .533, .044), "hull_iron", .007, cut=.064, segments=1)
    # The forward stiffeners converge in the tapered overhead above the helm.
    for side in SIDES:
        k.rod((side*1.536, 3.643, 2.613), (side*.683, 4.584, 2.613), .048, "panel", n=8)
    k.box((0, 4.555, 2.614), (1.716, .127, .103), "hull_land", .009, segments=1)
    k.box((0, 4.118, 2.628), (.689, .923, .077), "armor", .009, cut=.135, segments=1)


def radiator(k, x, y, width, height, count):
    """Open louvers set into a cast shroud above warm heat exchanger fins."""
    def rim_loop(margin, z):
        a, b = width/2 - margin, height/2 - margin
        return [(u, v, z) for u, v in rectangle(x-a, y-b, x+a, y+b, .065)]

    k.box((x, y, 2.839), (width+.067, height+.067, .062), "rubber", .009, cut=.117)
    k.box((x, y, 2.865), (width-.067, height-.067, .035), "black", cut=.081)
    shape = [(0, 2.853), (0, 2.902), (.062, 2.984), (.125, 2.984),
             (.151, 2.958), (.151, 2.853)]
    loft(k, [rim_loop(*p) for p in shape], "hull_iron", .008, closed=True)
    pitch = (height - .343) / count
    for i in range(count):
        v = y + (i - (count-1)/2) * pitch
        k.box((x, v, 2.893), (width-.282, pitch*.349, .024), "brass")
        k.box((x, v + pitch*.229, 2.951), (width-.279, pitch*.669, .021),
              "hull_land", .004, rot=(-.58, 0, 0), segments=1)
    for s in SIDES:
        u = x + s * (width / 2 - .09)
        k.box((u, y, 2.978), (.092, height-.216, .062), "armor", .009, cut=.018)
        for hand in SIDES:
            bolt(k, (u, y + hand*(height/2 - .182), 3.009), r=.028, mat="hull_wear")
        k.box((x, y + s*(height/2-.099), 2.985), (width*.369, .023, .011), "hull_ochre")


def lift_eye(k, x, y, z):
    for s in SIDES:
        k.box((x, y + s * .147, z + .041), (.127, .118, .094), "panel", .009, cut=.025)
        bolt(k, (x, y + s * .174, z + .088), r=.017, seat=False)
    handle = [(x, y+u, z+h) for u, h in ((-.127, .049), (-.127, .162),
                                          (.127, .162), (.127, .049))]
    k.pipe(elbows(handle, .073), .026, "hull_wear")
    k.rod((x, y-.068, z+.162), (x, y+.068, z+.162), .031, "paint")


def rails(k):
    # Slender pressure lines sit in real channels between the longerons.
    for side in SIDES:
        x = side * 1.943
        for sign, mat in ((-1, "copper"), (1, "hull_wear")):
            u = x + sign * .057
            k.rod((u, -5.259, 2.804), (u, 3.567, 2.804), .041, mat)
            k.box((x + sign * .144, -.846, 2.815), (.076, 8.88, .112), "panel", .009)
        for j, y in enumerate((-5.18, -3.94, -2.33, -1.04, 1.04, 2.18, 3.48)):
            span = .627 if j in (0, 3, 4, 6) else .247
            k.box((x, y, 2.845), (.438, span, .132), "armor", .011, cut=.056)
            k.box((x, y, 2.913), (.236, span-.064, .024), "hull_iron", .004, cut=.031, segments=1)
            for s in SIDES:
                bolt(k, (x + s*.167, y, 2.911), r=.023)
            if j in (0, 6):
                lift_eye(k, x, y, 2.925)
        for y in (-4.695, -1.661, .03, 2.687):
            k.box((x, y, 2.863), (.363, .063, .043), "hull_wear", .006, segments=1)


def registration(k):
    """Painted stencil with two bridges across the counter of the zero."""
    outer = rectangle(-.734, -.61, .029, .61, .128)
    inner = rectangle(-.505, -.404, -.20, .404, .047)
    for i in range(8):
        j = (i + 1) % 8
        shape = [outer[i], outer[j], inner[j], inner[i]]
        for side in SIDES:
            half = halfplane(shape, 0, side, .028)
            if half:
                k.panel(half, 2.853, 2.857, "ivory")
    one = [(.448, -.61), (.682, -.61), (.682, .61), (.435, .61), (.152, .385),
           (.152, .183), (.448, .333)]
    k.panel(one, 2.853, 2.857, "ivory")


def roof_panels(k):
    roof = rim(.687)
    for i, (a, b) in enumerate(((-5.386, -3.056), (-3.036, -1.217),
                                (-1.197, 1.197), (1.217, 3.504))):
        section = halfplane(halfplane(roof, 0, 1, a), 0, -1, -b)
        k.panel(section, 2.761, 2.834, "hull_slate" if i % 2 else "hull_iron", bevel=.014)
        for side in SIDES:
            x = 1.612 * side
            for y in (max(a + .114, -4.927), b - .114):
                bolt(k, (x, y, 2.834), r=.026, mat="hull_wear")
    # A broad quiet patch between the two banks keeps the number legible.
    k.box((0, 0, 2.84), (2.721, 1.848, .028), "hull_land", .007, cut=.237, segments=1)
    for side in SIDES:
        for y in (-.604, .604):
            bolt(k, (1.226 * side, y, 2.854), r=.025)
        k.box((side * 1.215, 0, 2.857), (.044, .54, .007), "paint")
        radiator(k, side*.819, -4.14, 1.268, 1.579, 10)
        lift_eye(k, 1.386 * side, -2.165, 2.834)
    registration(k)
    # Bolted heat shield between the aft exchangers and the loading ring.
    k.box((0, -2.122, 2.857), (2.257, 1.152, .067), "basalt", .013, cut=.137)
    k.box((0, -2.122, 2.897), (2.164, 1.071, .052), "hull_land", .009, cut=.12)
    for side in SIDES:
        for y in (-2.462, -1.782):
            bolt(k, (side*.966, y, 2.923), r=.025)
        k.box((side*.887, -2.122, 2.921), (.091, .362, .028), "hull_iron", .004, cut=.021, segments=1)
    k.box((0, -2.122, 2.928), (1.414, .72, .024), "hull_iron", .006, cut=.096, segments=1)
    k.box((0, -2.122, 2.944), (1.313, .631, .024), "hull_slate", .006, cut=.082, segments=1)
    for side in SIDES:
        for sign in SIDES:
            k.box((side*.612, -2.122 + .148*sign, 2.956), (.267, .072, .069),
                  "panel", .007, segments=1)
            bolt(k, (side*.54, -2.122 + .148*sign, 2.991), r=.021, mat="hull_oxide")
    radiator(k, 0, 2.324, 2.304, 1.334, 8)
    k.box((0, 2.324, 2.962), (.078, 1.216, .119), "panel", .011)


def retainers(k):
    """Shear keys straddle each transverse seam, bearing on the side rails."""
    for y in (-3.046, -1.207, 1.207, 3.522):
        k.box((0, y, 2.791), (3.416, .156, .077), "black")
        for side in SIDES:
            x = 1.461 * side
            k.box((x, y, 2.855), (.509, .191, .096), "hull_land", .011, cut=.045)
            k.box((x, y, 2.906), (.248, .213, .027), "hull_iron", .006, cut=.025, segments=1)
            k.box((x+.197*side, y, 2.897), (.067, .104, .019), "hull_enamel")
            for sign in SIDES:
                bolt(k, (x+sign*.072, y, 2.9195), r=.024)
            for sign in SIDES:
                for u in (.266, .946):
                    bolt(k, (u * side, y+.091*sign, 2.834), r=.019,
                         mat="hull_wear", seat=False)
    # Trapezoidal stiffeners distribute the load to the aft rail.
    for side in SIDES:
        coords = [(.214, -5.693), (1.392, -5.693), (1.77, -5.384),
                  (1.498, -5.167), (.624, -5.167)]
        k.panel([(x*side, y) for x, y in coords], 2.751, 2.847, "armor", bevel=.014)
        for x in (.695, 1.377):
            bolt(k, (x*side, -5.472, 2.847), r=.032)
        k.box((1.028*side, -5.506, 2.843), (.447, .095, .037), "basalt", .006, cut=.023, segments=1)


def visor(k):
    """Two shoulder fairings return the lid to the swept pressure brow."""
    def top(y):
        return 2.904 - (y-3.539)*.098

    def layer(outline, z):
        return [(x, y, top(y)+z) for x, y in outline]

    crown = halfplane(rim(.241, ROOF_RIM), 0, 1, 3.539)
    for side in SIDES:
        plate = halfplane(crown, side, 0, .014)
        loft(k, [[(x, y, 2.752) for x, y in plate], layer(plate, 0)], "hull_slate", .009)
        for y, x in ((3.879, 1.732), (4.279, 1.154), (4.583, .262), (3.823, .247)):
            bolt(k, (side*x, y, top(y)+.001), r=.024)
        border = halfplane(halfplane(rim(.27, ROOF_RIM), 0, 1, 3.56), side, 0, .043)
        for center, width in ((-3.289, .318), (-2.828, .106)):
            paint = stripe(border, center, width, .769)
            if len(paint) >= 3:
                loft(k, [layer(paint, -.002), layer(paint, .002)], "hull_enamel")
        rail = halfplane(plate, side*.506, 1, 4.746)
        if len(rail) >= 3:
            loft(k, [layer(rail, -.007), layer(rail, .023)], "hull_iron", .006)
    for y in (3.804, 4.563):
        k.box((0, y, top(y)+.016), (.248, .179, .051), "hull_land", .006,
              rot=(-.098, 0, 0), cut=.027)
        for side in SIDES:
            bolt(k, (.066*side, y, top(y)+.0415), r=.02, mat="hull_wear")


def build_roof(k):
    k.group("Roof")
    lid(k)
    rails(k)
    roof_panels(k)
    retainers(k)
    visor(k)
