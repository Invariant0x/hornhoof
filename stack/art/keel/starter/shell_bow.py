"""01 pressure bow. The end of the roof is set back from the pushing shoes."""

from math import hypot

from shell_parts import OUTLINE, SIDES, TOP, Edge, bolt, demister, halfplane, loft, rim, sill

SILL = 1.08
RAKE = .81
SWEEP = .16
FRAME = .158
HEADER = TOP - .034


def front(side, x, z, depth=0):
    """One half of the shallow V. Positive depth faces the pilot."""
    y = 6 + SWEEP * (1.14 - x) - RAKE * (z - SILL)
    return side*x, y-depth, z


# The lower stations follow the original pressure pan. The upper stations
# follow the shortened detachable lid. Both share the straight wall ends.
SHOULDER = ((2.40, 3.80), (2.115, 4.226), front(1, .972, HEADER)[:2])
ROOF_RIM = (OUTLINE[:3] + SHOULDER + (front(1, 0, HEADER)[:2],)
            + tuple((-x, y) for x, y in reversed(SHOULDER)) + OUTLINE[9:])


def aperture(side, margin, depth):
    # A slim bonded centre edge sits between the two eyes. The outer corner
    # sweeps aft to leave useful space for a load-bearing side post.
    corners = ((.052, 1.144, -.36, -1), (.842, 1.160, .56, -1),
               (1.006, 1.247, 1, -.31), (.787, 1.786, .91, .57),
               (.681, 1.839, .42, 1), (.077, 1.806, -.37, 1),
               (.016, 1.739, -.14, .41), (.016, 1.176, -.14, -.32))
    return [front(side, x+margin*dx, z+margin*dz, depth) for x, z, dx, dz in corners]


def frame(k, side):
    """Bridge the sill and header to a real octagonal through-hole."""
    def outside(depth):
        return [front(side, x, z, depth) for x, z in (
            (0, SILL), (1.14, SILL), (.972, HEADER), (0, HEADER))]

    verts = outside(FRAME) + aperture(side, .024, FRAME) + outside(0) + aperture(side, .024, 0)
    faces = []
    for i in range(4):
        nxt = (i+1) % 4
        a, b = 4 + 2*i, 4 + 2*nxt
        for face in ((i, nxt, a+1, a), (nxt, b, a+1)):
            faces.extend((tuple(reversed(face)), tuple(v+12 for v in face)))
        faces.append((i, nxt, nxt+12, i+12))
    for i in range(8):
        a, b = 4+i, 4+(i+1) % 8
        faces.append((a, a+12, b+12, b))
    if side > 0:
        faces = [tuple(reversed(f)) for f in faces]
    k.mesh(verts, faces, "hull_iron")


def glazing(k, side):
    def profile(stations):
        rings = [aperture(side, margin, d) for margin, d in stations]
        return [row[::-1] for row in rings] if side > 0 else rings

    # Continuous inner and outer retaining plates, compressed rubber between
    # them. The glass is held inside the rebate and has two real optical faces.
    skin = [(.058, .008), (.058, -.011), (.038, -.035),
            (.018, -.035), (.006, .004), (.006, .038)]
    loft(k, profile(skin), "panel", closed=True)
    loft(k, profile([(w, FRAME-d) for w, d in reversed(skin)]), "steel", closed=True)
    # The ceramic witness strips show whether the seal has slipped in service.
    rimline = aperture(side, .028, FRAME+.036)
    for a, b in ((0, 1), (2, 3), (4, 5)):
        k.rod(rimline[a], rimline[b], .008, "ivory", n=6)
    packing = [(.03, .136), (.03, .022), (.006, .018),
               (-.004, .038), (-.004, .12), (.006, .14)]
    loft(k, profile(packing), "rubber", closed=True)
    k.group("Glass")
    loft(k, profile([(.013, .093), (.013, .065)]), "glass")
    k.group("Bow")


def face_plate(k, side, shape, back, outer, mat, bevel=0):
    """Armour applied in the same two oblique planes as the windows."""
    if side > 0:
        shape = shape[::-1]
    loft(k, [[front(side, x, z, d) for x, z in shape] for d in (back, outer)], mat, bevel)


def brow(k, side):
    # A short blade above each window throws glare away from the pilot.
    ledge = [(.012, 1.899), (.697, 1.933), (.931, 1.874), (.983, 1.913),
             (.967, 1.999), (.718, 2.051), (.018, 2.024)]
    face_plate(k, side, ledge, .021, -.108, "hull_land", .009)
    visor = [(.021, 2.032), (.676, 2.068), (.979, 2.021), (.936, 2.446),
             (.781, 2.51), (.046, 2.51)]
    face_plate(k, side, visor, .008, -.029, "hull_slate", .008)
    strip = [(.709, 2.075), (.793, 2.062), (.623, 2.48), (.54, 2.48)]
    face_plate(k, side, strip, -.024, -.032, "hull_enamel")
    normal = (SWEEP*side, 1, RAKE)
    for x, z in ((.105, 2.101), (.884, 2.103), (.861, 2.416), (.116, 2.42)):
        bolt(k, front(side, x, z, -.03), normal, .022, "hull_wear")
    # Lateral columns widen toward the header. Keep the lower edge out of
    # the crew's line of sight over the top of the instruments.
    guard = [(1.067, 1.118), (1.125, 1.118), (1.029, 1.879),
             (.837, 1.861), (.856, 1.757), (1.076, 1.258)]
    face_plate(k, side, guard, .012, -.039, "armor", .007)
    face_plate(k, side, guard, FRAME+.031, FRAME-.012, "panel", .006)
    # Interior header and the two vertical stays meet the sloped cover at
    # the same station as the inboard ribs, clear of the optical surface.
    header = [(.036,1.921), (.754,1.961), (.946,2.043),
              (.946,2.293), (.746,2.389), (.059,2.412)]
    face_plate(k, side, header, FRAME+.056, FRAME-.012, "hull_slate", .008)
    lower = [(.055,1.924), (.743,1.964), (.907,2.032), (.868,2.084), (.058,2.001)]
    face_plate(k, side, lower, FRAME+.078, FRAME+.043, "panel", .006)
    k.rod(front(side,1.071,1.257,FRAME+.036), front(side,.877,1.827,FRAME+.036),
          .024, "hull_wear", n=8)
    for x, z in ((.124,2.146), (.816,2.216)):
        bolt(k, front(side, x, z, FRAME+.057), tuple(-c for c in normal), .023, "nickel")


def shoulder(side, upper, inner):
    """Sections at sill and roof. End faces mate to the side wall and frame."""
    z = HEADER if upper else SILL
    a, b, c = SHOULDER if upper else OUTLINE[3:6]
    if inner:
        a = rim(.24)[3]
        b = (b[0]-.164, b[1]-.106)
        c = (c[0], c[1]-FRAME)
    return [(side*x, y, z) for x, y in (a, b, c)]


def facet(k, side, index):
    """Fold a cheek along its diagonal. All cladding uses the same fold."""
    start = index
    finish = start+1
    loops = []
    for inside in (True, False):
        bottom, top = (shoulder(side, high, inside) for high in (False, True))
        loops.append((bottom[start], bottom[finish], top[finish], top[start]))
    faces = [(0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
             (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]
    if side < 0:
        faces = [f[::-1] for f in faces]
    k.mesh(loops[0]+loops[1], faces, "hull_iron")
    return loops


def cheek_point(planes, uv, distance):
    def place(uv, skin):
        u, v = uv
        weights = (1-max(u, v), max(u-v, 0), min(u, v), max(v-u, 0))
        return tuple(sum(w*x for w, x in zip(weights, coords)) for coords in zip(*skin))

    a, b = (place(uv, plane) for plane in planes)
    direction = tuple(y-x for x, y in zip(a, b))
    return tuple(y + distance*d/hypot(*direction) for y,d in zip(b, direction))


def cheek_plate(k, side, planes, shape, mat, inner=-.035, outer=.044, bevel=.006):
    # Both halves of a shaped panel are trimmed to its fold before lofting.
    for direction in SIDES:
        piece = halfplane(shape, direction, -direction, 0)
        if len(piece) < 3:
            continue
        if side < 0:
            piece.reverse()
        loft(k, [[cheek_point(planes, p, d) for p in piece] for d in (inner, outer)], mat, bevel)


def wing(k, side):
    # Folded pressure liner under a two-piece orbital debris shield.
    outer = facet(k, side, 0)
    cheek_plate(k, side, outer, [(.025,.08), (.176,.032), (.957,.032), (.95,.319),
                                  (.502,.849), (.038,.906)], "armor")
    cheek_plate(k, side, outer, [(.647,.773), (.952,.443), (.943,.951),
                                  (.211,.951)], "hull_land")
    shield = facet(k, side, 1)
    cheek_plate(k, side, shield, [(.036,.061), (.877,.035), (.957,.134), (.946,.45),
                                  (.803,.548), (.029,.343)], "hull_slate")
    cheek_plate(k, side, shield, [(.029,.389), (.84,.596), (.965,.515), (.946,.881),
                                  (.802,.951), (.039,.946)], "armor", outer=.071)
    cheek_plate(k, side, shield, [(.067,.414), (.221,.453), (.486,.921),
                                  (.333,.917)], "hull_enamel", .062, .074, 0)
    cheek_plate(k, side, shield, [(.266,.466), (.318,.48), (.577,.924),
                                  (.526,.923)], "hull_enamel", .062, .074, 0)
    for planes, distance, screws in (
        (outer, .044, ((.122,.132), (.814,.159), (.369,.796))),
        (shield, .044, ((.164,.131), (.852,.17), (.766,.422))),
        (shield, .071, ((.15,.816), (.757,.746), (.873,.833))),
    ):
        for uv in screws:
            p = cheek_point(planes, uv, distance)
            q = cheek_point(planes, uv, distance+1)
            bolt(k, p, tuple(y-x for x,y in zip(p, q)), .025, "hull_wear")

    inside = [(.104,.148), (.86,.119), (.929,.201), (.893,.761),
              (.629,.909), (.075,.796)]
    for planes in (outer, shield):
        cheek_plate(k, side, planes, inside, "armor", -.214, -.128)
        stay = [(.07,.03), (.143,.061), (.188,.82), (.369,.986),
                (.195,.986), (.098,.913)]
        cheek_plate(k, side, planes, stay, "panel", -.27, -.118)
    cheek_plate(k, side, shield, [(.134,.734), (.807,.683), (.967,.787),
                                  (.942,.874), (.23,.826)], "hull_wear", -.244, -.171)
    cheek_plate(k, side, shield, [(.727,.022), (.813,.04), (.898,.716),
                                  (.791,.662)], "panel", -.254, -.151)
    cheek_plate(k, side, shield, [(.199,.265), (.689,.298), (.716,.331),
                                  (.224,.31)], "steel", -.231, -.168)
    for n in range(5):
        v = .36+n*.067
        louver = [(.174,v), (.645,v+.024), (.637,v+.043), (.175,v+.019)]
        cheek_plate(k, side, shield, louver, "basalt", -.224, -.16, 0)


def crown(k):
    # Fixed metal lands under the lid. The gasket and visor lift with the lid.
    for i in range(3, 9):
        def plate(front, rear):
            outside, inside = rim(front, ROOF_RIM), rim(rear, ROOF_RIM)
            return [outside[i], outside[i+1], inside[i+1], inside[i]]
        k.panel(plate(.002, .168), TOP-.049, TOP-.007, "basalt")
        for u in (.008, .122):
            k.panel(plate(u, u+.035), TOP-.026, TOP, "hull_land", bevel=.004)


def bow(k):
    k.group("Bow")
    for index in range(3, 8):
        e = Edge(k, index)
        sill(e)
        demister(e)
    # A raised sill closes the V between the instrument deck and the nose.
    contour = [(-1.167, 5.731), (1.167, 5.731), (1.167, 5.987),
               (0, 6.211), (-1.167, 5.987)]
    k.panel(contour, 1.016, 1.099, "hull_land", bevel=.007)
    for side in SIDES:
        frame(k, side)
        glazing(k, side)
        brow(k, side)
        wing(k, side)
    crown(k)
