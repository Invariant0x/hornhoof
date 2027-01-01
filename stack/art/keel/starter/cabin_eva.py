"""One unoccupied pressure garment on a drying frame. Helmet and tether dock separately."""

from math import cos, pi, sin, tau

from cabin_parts import BOTH, X, Y, Part, band, buckle, cushion, meter, oval, surface


def fold(start, end, j, side):
    # The ridge curls over a compressed valley. Both die away on the taut side.
    lip, valley = [], []
    for i, (p, q) in enumerate(zip(start, end)):
        a = i*pi/8
        phase = side*.87 + j*2.63
        depth = .0095 * (.6 + .4*cos(2*a-phase)) * (.78 + .22*sin(3*a+phase))
        t = .47 + .23*cos(a+phase) + .12*sin(2*a - j*.91)
        for row, dt, dr in ((lip, -.094, .82), (valley, .083, -.71)):
            x, y, z = (v + (u-v)*(t+dt) for v, u in zip(p, q))
            row.append((x+depth*dr*cos(a), y+depth*dr*sin(a), z))
    return lip, valley


def bellows(f, sections, side=0):
    rows = []
    for j, (cx, cy, z, rx, ry) in enumerate(sections):
        row = []
        for i, (x, y, _) in enumerate(oval(cx, cy, z, rx, ry, power=.82, n=16)):
            slack = .036*sin(3.14*j + 1.44*i) + .019*cos(1.41*j + 1.09*i)
            tilt = .01*sin(i*pi/8 + .63*j+side) + .004*sin(1.17*i - .82*j)
            row.append((x+(x-cx)*slack, y+(y-cy)*slack, z+tilt))
        if j and (side or j < 6) and z-sections[j-1][2] > .032:
            rows.extend(fold(rows[-1], row, j, side))
        rows.append(row)
    surface(f, rows, "pressure")
    # Flat sewn tapes follow the creases without a hidden round tube under each seam.
    for i in (10, 14):
        u, v = cos(i*pi/8), sin(i*pi/8)
        tape = []
        for row in rows:
            x, y, z = row[i]
            tape.extend((x+.001*u-s*.004*v, y+.001*v+s*.004*u, z) for s in BOTH)
        f.faces(tape, [(j, j+1, j+3, j+2) for j in range(0, len(tape)-2, 2)], "hem", smooth=True)


def boot(f):
    f.box((0, -.046, .026), (.166, .319, .052), "rubber", .012, .044)
    f.box((0, -.044, .051), (.17, .313, .019), "brass", .006, .04)
    cushion(f, [(0, -.043, .058, .082, .157), (0, -.048, .097, .083, .148),
                (0, -.045, .122, .081, .133), (0, -.021, .151, .078, .107),
                (0, 0, .185, .068, .083)], "pressure", .56, 16)
    f.box((0, -.173, .087), (.156, .075, .064), "gunmetal", .012, .023)
    for i in range(4):
        f.box((0, -.127+i*.025, .128+i*.011), (.116, .011, .013), "hem")
    for s in BOTH:
        f.box((.079*s, -.049, .085), (.011, .082, .054), "webbing", .004)
        f.cyl((.087*s, -.049, .087), .014, .011, "brass", X, n=8)
        f.pipe([(.061*s, -.183, .116), (.062*s, -.119, .13), (.048*s, -.052, .164),
                (.039*s, -.054, .196)], .005, "webbing", n=6)
    for i in range(3):
        f.cyl((0, 0, .173+i*.024), .086, .018, "rubber", n=16, r2=.08)
    f.cyl((0, 0, .241), .089, .032, "anodised", n=14)


def leg(f, s):
    hip = f.at((s*.115, 0, 0))
    boot(hip.at((0, 0, 0), yaw=s*.105))
    bellows(hip, [(s*x, y, z, r, r*1.14) for z, x, y, r in (
        (.236, 0, 0, .079), (.277, .001, 0, .089), (.31, 0, .004, .076),
        (.335, 0, 0, .082), (.367, 0, .002, .074), (.406, 0, 0, .088),
        (.438, 0, -.011, .081), (.492, 0, -.029, .084), (.563, 0, -.017, .085),
        (.597, -.005, -.006, .079), (.618, -.007, -.005, .093),
        (.645, -.012, 0, .087), (.682, -.013, .003, .098), (.722, -.013, .004, .096),
        (.796, -.015, .01, .108), (.854, -.017, .012, .107), (.916, -.021, .02, .1))], s)
    hip.cyl((0, -.023, .508), .099, .105, "webbing", n=14)
    hip.cyl((0, -.01, .43), .094, .027, "webbing", n=16)
    hip.cyl((0, -.014, .433), .095, .009, "brass", n=16)
    hip.box((0, -.1, .35), (.071, .018, .112), "ivory", .007)
    for i in range(4):
        hip.box((0, -.112, .314+.023*i), (.044, .007, .006), "hem")
    for i in range(3):
        hip.cyl((-.007*s, .002, .583+i*.023), .095, .015, "hem", n=14, r2=.085)
    knee = hip.at((0, -.115, .514), pitch=pi/2)
    knee.box((0, 0, 0), (.143, .161, .044), "paint", .012, .027)
    knee.box((0, 0, .021), (.111, .132, .027), "anodised", .009, .019)
    for h in (-.035, 0, .035):
        knee.mark((0, h, .035), .072, .014, "basalt")
    pocket = hip.at((s*.043, -.099, .757), yaw=s*.46)
    pocket.box((0, 0, 0), (.12, .054, .146), "webbing", .014)
    pocket.box((0, -.021, .046), (.123, .021, .064), "pressure", .008)
    pocket.box((0, -.034, .014), (.026, .011, .048), "rubber", .004)
    for v in BOTH:
        pocket.box((v*.046, -.028, -.028), (.006, .005, .062), "brass")
    pocket.cyl((0, -.042, .009), .008, .005, "steel", Y, n=8)


def glove(f, s):
    f.cyl((0, 0, .144), .075, .038, "panel", n=16)
    f.cyl((0, 0, .114), .071, .022, "paint", n=16)
    f.cyl((0, 0, .165), .071, .011, "rubber", n=16)
    # CCW cross-sections are sewn from the fingertips to the cuff.
    cushion(f, [(0, -.004, .019, .041, .057), (0, -.005, .062, .046, .062),
                (0, 0, .118, .054, .049)], "pressure", .71, 16)
    f.box((s*.04, -.003, .06), (.019, .071, .065), "rubber", .008)
    for i in range(4):
        y = i*.026-.043
        z = (-.053, -.065, -.058, -.04)[i]
        finger = f.at((s*.019, y, 0), roll=s*.12, pitch=.068*(i-1))
        cushion(finger, [(-s*.035, 0, z, .012, .009), (-s*.021, 0, z+.005, .014, .012),
                         (0, 0, z+.021, .015, .013), (s*.004, 0, -.016, .014, .012),
                         (.006*s, 0, .009, .017, .012), (s*.004, 0, .036, .015, .014)],
                "hem", .83, 8)
        finger.ball((-.034*s, 0, z+.008), (.018, .0125, .013), "rubber", n=8, rings=5)
        finger.box((s*.019, 0, -.013), (.009, .019, .023), "webbing")
        finger.box((s*.019, 0, .026), (.014, .018, .015), "pressure")
    thumb = f.at((-s*.028, -.058, .036), pitch=-.48, roll=s*.48)
    thumb.ball((0, 0, 0), (.021, .022, .049), "pressure", n=10, rings=7)
    thumb.ball((0, .001, -.039), (.018, .017, .02), "rubber", n=8, rings=5)
    for i in range(3):
        f.box((s*.052, -.023+i*.023, .063), (.009, .012, .047), "hem")


def sleeve(f, s):
    arm = f.at((s*.261, 0, .821))
    bellows(arm, [(s*x, y, z, r, r*1.11) for z, x, y, r in (
        (.11, -.008, -.098, .052), (.145, -.003, -.096, .059), (.18, .008, -.087, .065),
        (.213, .017, -.064, .058), (.24, .019, -.056, .071), (.293, .027, -.037, .074),
        (.326, .027, -.012, .062), (.357, .021, -.005, .077), (.381, .021, -.009, .062),
        (.407, .015, 0, .079), (.49, .001, .012, .082), (.54, -.008, .008, .088),
        (.592, -.019, .011, .084), (.63, -.052, .017, .067), (.648, -.078, .019, .037))], s)
    glove(arm.at((.041*s, -.17, .027), pitch=-.205, roll=-s*.595, yaw=-s*.706), s)
    for i in range(3):
        arm.cyl((.022*s, -.009, .335+i*.025), .08, .014, "hem", n=14, r2=.075)
    forearm = arm.at((s*.03, -.115, .246), pitch=-.35, yaw=s*.23)
    forearm.box((0, 0, 0), (.086, .026, .129), "ivory", .011)
    forearm.box((0, -.017, .005), (.061, .016, .082), "panel", .005)
    for i in range(3):
        forearm.box((0, -.026, .03-i*.023), (.043, .004, .012), "phosphor" if i == 1 else "rubber")
    badge = arm.at((s*.013, .006, .47), roll=-s*.235)
    badge.cyl((0, 0, 0), .095, .05, "paint", n=16)
    badge.cyl((0, 0, .015), .096, .01, "brass", n=16)
    if s < 0:
        # Purge valve is reachable on the left upper arm.
        badge.cyl((0, -.08, .079), .045, .037, "gunmetal", Y, n=14)
        badge.cyl((0, -.103, .079), .034, .015, "anodised", Y, n=10)
        badge.box((0, -.117, .079), (.051, .019, .014), "steel", .004)


def torso(f):
    # Leave the neck ring hollow and dark, with the helmet parked high on a clear ledge.
    bellows(f, [(0, y, z, x, r) for z, y, x, r in (
        (.833, .024, .137, .093), (.868, .02, .186, .123), (.919, .019, .201, .136),
        (.973, .014, .177, .123), (1.013, .01, .193, .134), (1.066, .006, .184, .123),
        (1.138, 0, .192, .135), (1.241, .008, .21, .155), (1.326, .009, .218, .145),
        (1.388, .016, .235, .131), (1.437, .017, .21, .123), (1.48, .007, .145, .111))])
    cushion(f, [(0, .018, .925, .208, .149), (0, .018, .988, .199, .145)], "rubber", .78)
    f.box((0, -.128, .956), (.111, .037, .079), "brass", .009)
    f.box((0, -.148, .956), (.074, .01, .047), "basalt", .004)
    f.box((0, .14, 1.237), (.331, .185, .463), "gunmetal", .031, .044)
    f.spin((0, 0, 1.479), [(-.036, .147), (-.014, .155), (.015, .151), (.021, .135),
                          (.021, .104), (-.022, .103)], "steel", n=28, closed=True)
    f.cyl((0, 0, 1.478), .106, .008, "black", n=24)
    f.ring((0, 0, 1.499), .119, .007, "rubber", n=20, m=5)
    for i in range(10):
        a = i*pi/5
        f.screw(.139*cos(a), .139*sin(a), 1.5, .008)
    f.ring((0, 0, 1.482), .153, .008, "brass", n=22, m=5)
    for s in BOTH:
        band(f, [(s*.136, .14, 1.381), (s*.153, .118, 1.442), (s*.171, .051, 1.47),
                 (s*.18, -.044, 1.466), (s*.176, -.117, 1.414), (s*.159, -.162, 1.335),
                 (s*.156, -.152, 1.229), (s*.141, -.109, 1.145)], .048, .009, "webbing")
        buckle(f.at((s*.158, -.164, 1.309), pitch=pi/2), .052, .048, "steel")
        f.cyl((s*.102, -.135, 1.086), .047, .047, "panel", Y, n=12)
        f.cyl((s*.102, -.165, 1.086), .031, .021, "brass" if s > 0 else "red", Y, n=12)
        f.pipe([(s*.102, -.163, 1.086), (s*.106, -.191, 1.079), (s*.147, -.192, 1.048),
                (s*.207, -.147, 1.043), (s*.215, .028, 1.048), (s*.153, .15, 1.112)], .018, "rubber")
    chest = f.at((0, -.159, 1.27), pitch=pi/2-.13)
    chest.box((0, 0, 0), (.284, .226, .084), "paint", .009, .031)
    chest.box((0, 0, .04), (.234, .176, .022), "anodised", .005, .018)
    meter(chest.at((-.047, .022, .05)), .051, 1.28)
    chest.box((.055, .026, .052), (.091, .082, .012), "screen", .004)
    chest.label("O2", (.055, .044, .059), .035, "ink")
    for i in range(4):
        chest.mark((.024+.02*i, .009, .059), .014, .021, "phosphor" if i < 3 else "panel")
    for s in BOTH:
        for t in BOTH:
            chest.screw(.121*s, .077*t, .042, .009)
        chest.cyl((s*.065, -.054, .056), .019, .02, "basalt", n=10)
        chest.box((s*.065, -.054, .069), (.013, .029, .012), "steel" if s > 0 else "red", .003)


def visor(f):
    # A continuous, curved gold visor with real volume between it and the helmet.
    rows = []
    for j in range(15):
        t = (j-7)/7
        phi = t*.68
        half = 1.19-.19*t**6
        rows.append([(.219*sin(i*half/12)*cos(phi), -.244*cos(i*half/12)*cos(phi)-.023,
                      .216*sin(phi)+.007) for i in range(-12, 13)])
    # This patch runs across the face rather than wrapping around the shell.
    pts = [p for row in rows for p in row]
    n = len(rows[0])
    faces = [(i, i+1, i+n+1, i+n) for i in range(len(pts)-n) if i % n < n-1]
    f.faces(pts, faces, "aurum", smooth=True)
    edge = rows[0] + [r[-1] for r in rows[1:]] + list(reversed(rows[-1][:-1])) + [r[0] for r in rows[-2::-1]]
    f.pipe(edge, .015, "rubber", n=6)
    # The brow shades the upper edge of the visor and carries the headlamp.
    brow = rows[-1]
    f.pipe([(x, y-.007, z+.016) for x, y, z in brow], .018, "ivory", n=6)


def helmet(f):
    f.ball((0, .008, 0), (.202, .216, .224), "ivory", n=24, rings=15)
    f.cyl((0, 0, -.198), .153, .046, "panel", n=24, bevel=.006)
    f.ring((0, 0, -.188), .15, .008, "brass", n=24)
    visor(f)
    for s in BOTH:
        f.cyl((s*.196, -.019, .011), .087, .043, "panel", X, n=20, bevel=.006)
        f.cyl((s*.219, -.019, .011), .063, .013, "brass", X, n=16)
        f.cyl((s*.229, -.019, .011), .044, .013, "gunmetal", X, n=12)
        f.cyl((s*.238, -.019, .011), .017, .008, "steel", X, n=6)
        f.pipe([(s*.21, -.025, .04), (s*.189, -.046, .103), (s*.131, -.069, .163),
                (s*.096, -.084, .187)], .014, "ivory")
    f.box((0, -.15, .179), (.188, .131, .047), "anodised", .01, .026)
    f.box((0, -.213, .179), (.143, .014, .036), "basalt", .004)
    for s in BOTH:
        f.box((s*.033, -.22, .18), (.049, .009, .022), "phosphor", .002)


def reel(f):
    # The wall bearing carries a drum, wound line, inspection cap and captive snap hook.
    f.cyl((-.077, 0, 0), .097, .612, "gunmetal", X, n=20)
    f.cyl((0, 0, 0), .17, .31, "rubber", X, n=24)
    for s in BOTH:
        f.cyl((s*.169, 0, 0), .237, .033, "panel", X, n=28, bevel=.007)
        f.cyl((s*.177, 0, 0), .199, .023, "brass", X, n=24)
    # Ten helical turns feed through the captive fairlead as one length of line.
    line = []
    for i in range(10*18 + 1):
        a = pi+i*tau/18
        line.append((-.14+i*.028/18, .183*cos(a), .183*sin(a)))
    cap = f.at((.19, 0, 0), roll=pi/2)
    cap.cyl((0, 0, 0), .165, .02, "basalt", n=24)
    for i in range(3):
        fin = cap.at((0, 0, 0), yaw=i*tau/3)
        fin.box((.108, 0, .01), (.139, .052, .023), "anodised", .005, .012)
        fin.screw(.143, 0, .022, .014)
    cap.cyl((0, 0, .019), .076, .044, "steel", n=12)
    cap.cyl((0, 0, .041), .063, .021, "basalt", n=10)
    cap.at((0, 0, .058), yaw=-.46).box((0, 0, 0), (.096, .031, .029), "paint", .006)
    line.extend([(.141, -.183, -.169), (.137, -.161, -.278),
                 (.129, -.133, -.389), (.133, -.135, -.478)])
    f.pipe(line, .014, "tie", n=5)
    f.box((-.092, -.161, -.278), (.424, .096, .064), "gunmetal", .008)
    for s in BOTH:
        f.cyl((.129, -.161+s*.032, -.28), .02, .094, "brass", X, n=12)
    f.box((.178, -.161, -.278), (.019, .118, .053), "panel", .007)
    f.cyl((.133, -.135, -.437), .025, .019, "paint", n=10)
    f.cyl((.133, -.135, -.465), .02, .081, "panel", n=10)
    hook = f.at((.133, -.135, -.546), pitch=pi/2, yaw=1.07)
    hook.pipe([(0, .046, 0), (-.028, .039, 0), (-.049, -.038, 0), (-.038, -.067, 0),
               (.003, -.071, 0), (.031, -.049, 0), (.014, .028, 0), (0, .046, 0)], .009, "steel")
    hook.at((.023, -.008, 0), yaw=.22).cyl((0, 0, 0), .014, .052, "paint", Y, n=10)


def rack(f):
    f.box((0, 0, .057), (.852, 1.872, .114), "gunmetal", .014, .174)
    f.box((-.005, 0, .112), (.785, 1.789, .019), "panel", .006, .156)
    f.box((-.361, 0, 1.205), (.104, 1.721, 2.254), "basalt", .018, .03)
    for y in (-.78, .11, .78):
        f.box((-.285, y, 1.233), (.094, .078, 2.302), "panel", .008, .013)
        f.box((-.239, y, 1.301), (.018, .036, 2.029), "brass", .006)
        for z in (.246, 1.657, 2.239):
            f.box((-.262, y, z), (.12, .094, .065), "gunmetal", .01)
    for side in BOTH:
        f.screw(.28, side*.737, .122, .016)
        f.box((.345, side*.315, .124), (.02, .446, .007), "paint")
    f.box((-.205, -.334, 1.428), (.28, .388, .099), "steel", .012, .04)
    # Shoulder yoke and a pair of drop links under the helmet shelf.
    f.cyl((-.254, -.31, 1.69), .028, .852, "steel", Y)
    for s in BOTH:
        x, y = -.007+s*.105, -.285+s*.159
        f.pipe([(-.289, y, 1.69), (x-.045, y, 1.69), (x-.012, y, 1.677),
                (x, y, 1.65), (x, y, 1.54)], .018, "steel")
        f.cyl((x, y, 1.584), .032, .067, "basalt")
        f.cyl((x, y, 1.565), .034, .015, "paint")
    f.box((.011, -.223, 1.814), (.666, .583, .054), "panel", .012, .091)
    f.cyl((.042, -.207, 1.843), .197, .024, "rubber", n=24)
    f.box((-.261, -.34, 2.405), (.126, .97, .06), "gunmetal", .012, .026)
    f.box((-.197, -.34, 2.395), (.029, .576, .021), "amber", .005)
    f.k.light(f.point((.28, -.417, 2.315)), "ffbd72", 2.6, radius=.18)
    f.box((-.21, .014, 1.951), (.093, .084, .281), "gunmetal", .011)
    f.box((-.162, .014, 1.958), (.023, .051, .173), "lamp", .007)
    f.box((-.303, .427, .404), (.092, .525, .317), "panel", .007, .033)
    for i in range(7):
        f.box((-.255, .427, .318+i*.029), (.021, .431, .014), "basalt")
    for i in range(4):
        f.box((.191, .41+.087*i, .123), (.278, .023, .011), "basalt")
    f.box((-.233, .435, 1.229), (.217, .501, .537), "gunmetal", .019, .038)
    f.box((-.217, .44, 1.878), (.266, .518, .093), "panel", .011, .049)
    f.box((-.087, .44, 1.872), (.021, .308, .037), "amber", .004)


def build(k):
    k.group("Eva")
    k.finish("hem", "827A69", metal=.02, rough=.78, kind="fabric")
    f = Part(k).at((1.63, -2.42, 0), yaw=pi)
    rack(f)
    suit = f.at((.11, -.362, .122), yaw=.986)
    for s in BOTH:
        leg(suit, s)
        sleeve(suit, s)
    torso(suit)
    helmet(f.at((.042, -.207, 2.076), yaw=.818))
    reel(f.at((.101, .444, 1.23)))
