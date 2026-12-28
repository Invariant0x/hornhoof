"""01 flight deck. Switch reach and the knee recess are dimensioned from the seat pan."""

from math import cos, pi, sin, tau

from cabin_parts import BOTH, X, Part, arc, band, buckle, cushion, meter, oval, polar, pull, surface


def trace(f, points, width, depth, mat):
    # A single layer of glass with fine linework needs no line bevel or back faces.
    verts, faces = [], []
    for (x, y), (u, v) in zip(points, points[1:]):
        scale = .5 * width / ((u-x)**2 + (v-y)**2)**.5
        dx, dy = (v-y)*scale, (x-u)*scale
        j = len(verts)
        verts.extend([(x+dx, y+dy, depth), (u+dx, v+dy, depth),
                      (u-dx, v-dy, depth), (x-dx, y-dy, depth)])
        faces.append((j, j+1, j+2, j+3))
    f.faces(verts, faces, mat)


def radar(f):
    for r in (.049, .099, .148):
        arc(f, r, .0042, .0014, "graticule", n=40)
    for i in range(8):
        p = f.at((0, 0, 0), yaw=i*pi/4)
        p.mark((.077, 0, .0018), .13, .0035, "graticule")
    trace(f, [(0, 0), (.079, .122)], .006, .0023, "phosphor")
    trace(f, [(-.014, -.011), (0, .013), (.014, -.011)], .006, .0029, "ink")
    for x, y in ((-.095, .063), (.096, -.033), (-.028, -.087)):
        f.mark((x, y, .0021), .015, .012, "phosphor")
    p = f.at((.059, .091, 0))
    p.mark((0, 0, .003), .012, .012, "cyan")
    for s in BOTH:
        trace(p, [(s*.008, -.018), (s*.021, -.018), (s*.021, .018), (s*.008, .018)],
              .0046, .0036, "ink")


def orbit(f):
    arc(f, .148, .004, .001, "graticule", n=44)
    arc(f, .12, .004, .0012, "graticule", .71, 3.79, 20)
    f.disc((-.021, -.012, .0016), .044, "graticule", n=24)
    f.disc((-.013, -.017, .002), .041, "screen", n=24)
    track = f.at((.012, -.004, 0), yaw=.63)
    trace(track, [(.128*cos(i*pi/20), .066*sin(i*pi/20)) for i in range(41)],
          .006, .0024, "phosphor")
    trace(track, [(-.144, 0), (.116, 0)], .0037, .0019, "graticule")
    track.disc((-.126, -.012, .0031), .011, "ink", n=8)
    track.mark((.095, .045, .0021), .016, .016, "phosphor")


def attitude(f):
    horizon = f.at((0, 0, 0), yaw=-.22)
    bottom = [polar(pi+i*pi/20, .148, .001) for i in range(21)]
    horizon.faces(bottom, [tuple(range(len(bottom)))], "anodised")
    arc(f, .148, .0045, .0013, "graticule", n=44)
    for i in range(-3, 4):
        r = (.065 if i % 2 == 0 else .033) if i else .147
        for s in BOTH:
            x, y = r*s, i*.032
            trace(horizon, [(.012*s, y), (x, y), (x, y-.009)],
                  .005 if i else .007, .0018, "ink" if i else "phosphor")
    trace(f, [(-.113, 0), (-.032, 0), (0, -.021), (.032, 0), (.113, 0)], .008, .0027, "phosphor")
    trace(f, [(-.011, .118), (0, .135), (.011, .118)], .005, .0026, "ink")


def scope(f, mode):
    # The smallest major stroke spans a pixel from the aft side of the seat.
    for i in range(24):
        a = i*tau/24
        r = .137 if i % 3 else .124
        trace(f, [polar(a, t, 0)[:2] for t in (r, .148)], .005, .0021, "graticule")
    {-1: orbit, 0: radar, 1: attitude}[mode](f)


def crt(f, mode):
    w = .555 if mode == 0 else .482
    h = .436 if mode == 0 else .426
    f.box((0, 0, -.092), (w, h, .178), "basalt", .01, .039)
    f.box((0, 0, -.014), (w-.019, h-.018, .042), "brass" if mode == 0 else "anodised", .006, .03)
    f.box((0, 0, .008), (w-.043, h-.042, .026), "rubber", .006, .02)
    f.box((0, 0, .014), (w-.09, h-.085, .017), "screen", .003, .015)
    scope(f.at((0, 0, .0225)), mode)
    for s in BOTH:
        for v in BOTH:
            f.screw(s*(w*.5-.037), v*(h*.5-.034), .021, .011)
        x = s*(w*.5-.068)
        for i in range(7):
            f.mark((x, .032*(i-3), .024), .013 if i%3 else .027, .006, "graticule")
        for i in range(2):
            f.mark((x-s*i*.027, -.137, .0246), .018, .012, "phosphor" if i else "graticule")
    if mode == 0:
        f.label("034", (.183, .134, .025), .04, "phosphor")
        f.label("2.8", (-.189, .134, .025), .04, "phosphor")
    f.box((0, h*.5-.012, .021), (w-.11, .021, .051), "basalt", .004)


def telemetry(f, side):
    f.box((0, 0, -.084), (.33, .396, .178), "basalt", .01, .031)
    f.box((0, 0, .004), (.311, .372, .016), "anodised", .005, .025)
    f.box((0, .026, .01), (.27, .287, .012), "gunmetal", .004, .017)
    for s in BOTH:
        meter(f.at((s*.064, .087, .016)), .06, 1.54 + side*.45 + s*.26)
        f.screw(s*.124, -.156, .013)
    f.box((0, -.026, .016), (.239, .073, .012), "screen", .003)
    f.label("118.40" if side < 0 else "O2  20.9", (0, -.026, .023), .054, "phosphor")
    for i in range(7):
        f.mark((.031*(i-3), -.085, .017), .024, .016, "graticule" if i < 5 else "black")
    for i in range(3):
        knob(f.at((.066*(i-1), -.142, .012)), .023, .63*i-.42)


def knob(f, r, yaw):
    f.spin((0, 0, 0), [(-.004, r*1.2), (.007, r*1.2), (.009, r),
                       (.027, r*.94), (.03, r*.84)], "steel", n=12)
    f.disc((0, 0, .03), r*.84, "black", n=12)
    f.at((0, 0, 0), yaw=yaw).mark((0, r*.43, .0307), .005, r*.72, "ink")


def switch_bank(f, s):
    f.box((0, 0, -.014), (.393, .295, .029), "panel", .008, .024)
    for dx in BOTH:
        for dy in BOTH:
            f.screw(.171*dx, .122*dy, .001, .008)
    f.box((0, .073, .002), (.312, .127, .012), "black", .004, .012)
    for j in range(2):
        y = .045 + .056*j
        for i in range(5):
            x = .059*(i-2)
            lit = (i == 2 and j) or i == (4 if s > 0 else 0)
            f.box((x, y, .014), (.05, .044, .016), "phosphor" if lit else "panel")
            f.mark((x, y+.006, .023), .029, .007, "black" if lit else "ink")
    for i in range(5):
        x = .06*(i-2)
        f.mark((x, -.029, .0015), .037, .012, "phosphor" if i % 3 else "black")
        f.cyl((x, -.085, .006), .018, .012, "brass", n=6)
        f.at((x, -.085, .01), pitch=-.45 if i % 3 else .43).cyl((0, 0, .018), .006, .041, "steel", n=8, r2=.01)
    for x in (-.151, -.031, .151):
        f.pipe([(x, -.119, 0), (x, -.119, .039), (x, -.112, .046),
                (x, -.064, .046), (x, -.054, .037), (x, -.054, 0)], .004, "steel", n=6)


def keyboard(f):
    f.box((0, 0, -.011), (.638, .286, .024), "gunmetal", .008, .028)
    f.box((0, .074, .003), (.407, .089, .01), "screen", .003, .007)
    f.label("HDG 034   /   ALT 187", (0, .077, .010), .038, "phosphor")
    f.box((0, -.06, .002), (.424, .129, .011), "black", .003, .009)
    for s in BOTH:
        knob(f.at((s*.254, .071, .003)), .037, s*.41)
        for i in range(3):
            f.box((s*.263, -.024-.04*i, .009), (.059, .031, .014), "ivory" if i == 2 else "basalt")
    for i in range(8):
        for j in range(3):
            x, y = (i-3.5)*.051, -.02-j*.04
            f.box((x, y, .012), (.043, .032, .014), "red" if i == 7 and j == 2 else "panel")
            f.mark((x, y, .02), .019, .005, "ink")


def knee_well(f, s):
    upright = f.at((s*.813, 4.611, 0))
    upright.box((0, 0, .345), (.723, .63, .69), "basalt", .023, .078)
    upright.box((0, 0, .055), (.759, .666, .109), "gunmetal", .018, .077)
    door = upright.at((0, -.314, .384), pitch=pi/2)
    door.box((0, 0, 0), (.558, .497, .031), "panel", .012, .041)
    door.box((.127*s, .013, .018), (.187, .372, .013), "black", .004, .009)
    for i in range(11):
        door.box((.127*s, .031*i-.144, .029), (.176, .014, .014), "gunmetal")
    pull(door.at((-.111*s, .134, .014)), .124, depth=.036)
    door.box((-.115*s, -.134, .018), (.135, .024, .008), "brass")
    for v in BOTH:
        door.screw(-s*.222, v*.208, .016)
    # Suspended pedals, axis and rubber tread face the pilot.
    pedal = f.at((s*.148, 4.344, .13), pitch=.80)
    pedal.box((0, 0, 0), (.145, .257, .051), "steel", .011, .028)
    for i in range(6):
        pedal.box((0, .034*(i-2.5), .027), (.131, .021, .012), "rubber")
    f.pipe([(s*.148, 4.34, .127), (s*.148, 4.54, .12), (s*.148, 4.58, .03)], .027, "panel")
    f.box((s*.148, 4.529, .026), (.152, .265, .052), "gunmetal", .01, .027)


def bridge(f):
    # Demister trunk closes the space under the raked glass, with vents at the sill.
    f.k.panel([(-1.196, 4.74), (1.196, 4.74), (1.196, 5.253), (.852, 5.678),
               (-.852, 5.678), (-1.196, 5.253)], .655, .836, "gunmetal", bevel=.014)
    f.box((0, 5.104, .83), (1.761, .469, .097), "basalt", .01, .119)
    f.box((0, 5.444, .846), (1.735, .404, .032), "panel", .011, .086)
    for s in BOTH:
        grate = f.at((s*.406, 5.445, .861))
        grate.box((0, 0, 0), (.748, .265, .014), "black", .004, .045)
        for i in range(7):
            grate.box((0, (i-3)*.032, .013), (.682, .015, .014), "gunmetal")
        grate.box((0, 0, .017), (.026, .297, .015), "panel", .004)
        grate.box((0, .146, .004), (.579, .012, .012), "phosphor")
        grate.screw(0, .129, .024)
        f.box((.932*s, 5.091, .836), (.357, .432, .051), "panel", .008, .072)
        for t in BOTH:
            grate.screw(.343*t, -.116, .009)
            f.box((s*.934+.081*t, 5.094, .861), (.042, .296, .019), "basalt", .004)


def helm(f):
    f.k.group("Helm")
    for s in BOTH:
        knee_well(f, s)
    f.box((0, 4.636, .703), (2.55, .80, .144), "gunmetal", .024, .174)
    f.box((0, 4.818, .787), (1.983, .421, .067), "basalt", .011, .084)
    f.box((0, 4.248, .701), (2.18, .026, .047), "rubber", .009)
    for s in BOTH:
        f.box((s*.795, 4.241, .704), (.252, .021, .015), "phosphor", .004)
        f.k.light(f.point((s*.705, 4.164, .805)), "ffae60", 2.2, radius=.19)
    bridge(f)
    f.at((0, 4.44, .746), pitch=.13).box((0, 0, 0), (1.56, .411, .078), "basalt", .006, .032)
    keyboard(f.at((0, 4.407, .800), pitch=.13))
    # Keep the coaming below the sill-to-eye line for a seated pilot at z=1.205.
    crt(f.at((0, 4.912, .981), pitch=.727), 0)
    for s in BOTH:
        crt(f.at((s*.532, 4.839, .971), pitch=.742, yaw=-s*.281), s)
        telemetry(f.at((s*.934, 4.677, .956), pitch=.74, yaw=-s*.536), s)
        switch_bank(f.at((s*.552, 4.386, .805), pitch=.13), s)
        flank = f.at((s*.906, 4.325, .785), pitch=.13)
        flank.box((0, 0, 0), (.228, .146, .045), "basalt", .008, .021)
        knob(flank.at((s*.065, .006, .02)), .027, .47*s)
        for t in BOTH:
            flank.box((-.034*s+.023*t, .002, .028), (.036, .089, .018), "red", .006)
            flank.box((-.034*s+.023*t, -.024, .038), (.023, .009, .005), "ink")
        f.box((s*.965, 4.731, .772), (.448, .452, .081), "anodised", .01, .064)
        console_cheek = f.at((s*1.182, 4.556, .784), yaw=-s*.28)
        console_cheek.box((0, 0, 0), (.146, .408, .084), "panel", .012, .04)
        for i in range(8):
            console_cheek.mark((0, .031*(i-3.5), .043), .095, .014, "black")


def pedestal(f):
    f.box((0, -.018, .023), (.572, .772, .046), "gunmetal", .012, .084)
    for s in BOTH:
        track = f.at((s*.208, -.018, .046))
        track.box((0, 0, .013), (.077, .671, .028), "black", .006, .02)
        track.box((0, 0, .023), (.036, .645, .024), "steel", .005)
        track.box((0, 0, .044), (.072, .427, .038), "basalt", .008)
        for y in (-.312, .312):
            track.screw(0, y, .036, .012)
    f.box((0, -.023, .114), (.518, .393, .062), "panel", .014, .076)
    f.spin((0, -.034, 0), [(.136, .178), (.146, .183), (.177, .183), (.184, .153), (.184, .118)],
           "anodised", n=20)
    pleats = [(.18 + i*.016, .142 if i % 2 else .126) for i in range(7)]
    f.spin((0, -.034, 0), pleats, "rubber", n=16)
    f.cyl((0, -.034, .272), .17, .043, "steel", n=20)
    f.box((0, -.015, .311), (.578, .581, .081), "gunmetal", .017, .105)
    f.box((0, -.005, .351), (.547, .54, .044), "oxblood", .015, .065)


def upholstery(f):
    cushion(f, [(0, 0, .354, .23, .23), (0, 0, .369, .268, .261),
                (0, 0, .414, .268, .259), (0, 0, .444, .248, .244),
                (0, 0, .451, .22, .223), (0, 0, .456, .157, .182)], "leather", .35, 32)
    welt = oval(0, 0, .413, .269, .26, .35, 32)
    f.pipe(welt + welt[:1], .0034, "welt", n=6)
    # Contoured, sloping back with a leather rear panel visible from the aft hatch.
    back = f.at((0, -.279, .37), pitch=.154)
    cushion(back, [(0, 0, 0, .214, .056), (0, 0, .049, .274, .081),
                   (0, 0, .251, .268, .092), (0, 0, .421, .281, .087),
                   (0, 0, .625, .305, .088), (0, 0, .717, .262, .081),
                   (0, 0, .741, .193, .065)], "oxblood", .38, 28)
    for i, w in enumerate((.234, .223, .238, .247)):
        p = back.at((0, .088, .101+.146*i))
        cushion(p, [(0, 0, -.076, w*.88, .029), (0, 0, -.058, w, .047),
                    (0, .004, 0, w, .057), (0, 0, .058, w, .048),
                    (0, 0, .073, w*.91, .032)], "leather", .43, 16)
    for s in BOTH:
        bolster = back.at((s*.237, .084, .048), yaw=-s*.20)
        cushion(bolster, [(0, 0, .01, .042, .049), (0, 0, .083, .057, .099),
                          (-.013*s, 0, .283, .053, .092), (.011*s, 0, .519, .055, .091),
                          (.029*s, 0, .59, .05, .072), (.006*s, 0, .646, .038, .047)],
                "oxblood", .53, 16)
        bolster.pipe([(0, .073, .04), (0, .099, .083), (-s*.013, .092, .283),
                      (.011*s, .091, .519), (.029*s, .072, .59), (.006*s, .047, .646)],
                     .0035, "welt", n=5)
    return back


def headrest(back):
    # The two padded wings tuck toward the pilot. Piping follows the hide seam,
    # including the back and top visible from the centre aisle.
    pad = back.at((0, .021, .887), roll=pi/2)
    shoulder = [(.109, .003, .094, .094), (.143, .012, .097, .101),
                (.173, .022, .094, .102), (.201, .028, .078, .083), (.211, .029, .052, .057)]
    rows = [(0, y, s*x, h, d) for s in BOTH
            for x, y, h, d in (reversed(shoulder) if s < 0 else shoulder)]
    cushion(pad, rows, "leather", power=.49, n=16)
    for s in BOTH:
        bead = oval(0, .012, .143*s, .097, .101, power=.49, n=16)
        pad.pipe(bead + bead[:1], .0042, "welt", n=5)
        back.cyl((s*.103, 0, .773), .016, .127, "steel", n=10)
        back.cyl((s*.103, 0, .744), .027, .034, "basalt", n=10)


def shoulder_straps(back):
    for s in BOTH:
        back.box((s*.172, -.049, .634), (.089, .086, .047), "gunmetal", .008)
        strap = [(s*x, y, z) for x, y, z in
                 ((.172, -.098, .614), (.172, -.093, .704), (.172, -.070, .73),
                  (.174, .017, .747), (.164, .081, .709), (.157, .106, .644),
                  (.139, .149, .568), (.137, .151, .355), (.108, .151, .179),
                  (.103, .162, .106), (.094, .215, .064), (.075, .265, .049))]
        band(back, strap, .049, .008, "webbing")
        buckle(back.at((s*.14, .153, .548), pitch=-pi/2), .059, .061)
        back.at((s*.075, .26, .049), roll=.06*s).box((0, 0, 0), (.067, .052, .017), "steel", .004)
        back.box((s*.075, .26, .060), (.04, .032, .008), "rubber", .003)


def rear_frame(back):
    # Drawn alloy bucket with a padded upper cover and a removable lower grille.
    plate = back.at((0, -.093, .362), pitch=pi/2)
    outline = [(-.147, -.277), (.147, -.277), (.205, -.197), (.221, .173),
               (.169, .224), (-.169, .224), (-.221, .173), (-.205, -.197)]
    surface(plate, [[(x*r, y*r, z) for x, y in outline]
                    for r, z in ((1, -.031), (1, .005), (.948, .022), (.88, .022), (.835, .01))],
            "anodised", smooth=False)
    plate.box((0, .023, .014), (.337, .33, .021), "rubber", .005, .023)
    for i in range(2):
        y = -.057+i*.154
        plate.box((0, y, .024), (.319, .147, .036), "leather", .012, .019, segments=2)
        plate.mark((0, y+.055, .043), .263, .005, "welt")
    plate.box((0, -.184, .014), (.287, .088, .022), "basalt", .006, .019)
    for i in range(5):
        plate.mark(((i-2)*.048, -.185, .026), .031, .051, "black")
    plate.box((0, .092, .045), (.13, .071, .012), "anodised", .003, .008)
    plate.label("01", (0, .092, .052), .063, "ink")
    for s in BOTH:
        plate.screw(s*.048, .092, .051, .008)
        rail = plate.at((s*.226, -.05, -.002), yaw=-.056*s)
        rail.box((0, 0, 0), (.048, .532, .064), "steel", .008)
        rail.mark((0, 0, .033), .022, .328, "anodised")
        for t in BOTH:
            rail.box((0, .21*t, .003), (.069, .085, .079), "gunmetal", .007)
            rail.screw(0, .21*t, .043, .016)
        # Shoulder belts loop over the crosspins instead of disappearing into the pad.
        plate.cyl((s*.172, .273, -.001), .014, .103, "anodised", X, n=10)
        for u in BOTH:
            plate.box((s*.172+u*.041, .267, -.01), (.014, .059, .038), "steel", .004)


def controls(f, s):
    arm = f.at((s*.351, 0, 0))
    arm.box((-.025*s, -.157, .467), (.066, .14, .293), "gunmetal", .01, .021)
    arm.cyl((-.027*s, -.156, .371), .075, .159, "panel", axis=X, bevel=.009)
    arm.cyl((.053*s, -.156, .371), .053, .012, "brass", axis=X)
    arm.cyl((.063*s, -.156, .371), .03, .012, "basalt", axis=X, n=8)
    arm.box((0, .106, .602), (.146, .657, .092), "gunmetal", .021, .043)
    arm.box((0, -.051, .671), (.125, .337, .084), "leather", .016, .032, segments=2)
    arm.box((0, .275, .655), (.134, .268, .043), "panel", .009, .022)
    for i in range(3):
        arm.box((.033*(i-1), .181, .68), (.022, .028, .009), "phosphor" if i == 2 else "basalt")
    if s > 0:
        arm.spin((0, .316, .672), [(.0, .056), (.018, .057), (.022, .042), (.029, .048),
                                 (.037, .034), (.045, .039), (.056, .025)], "rubber", n=16)
        grip = arm.at((0, .316, .719), pitch=-.14)
        grip.cyl((0, 0, .059), .028, .141, "rubber", n=12, r2=.023)
        grip.box((0, -.013, .132), (.078, .079, .065), "basalt", .018)
        grip.cyl((.014, -.026, .167), .012, .012, "red", n=12)
        grip.cyl((-.014, -.022, .168), .009, .015, "steel", n=10)
        grip.box((0, .026, .093), (.028, .021, .043), "red", .006)
    else:
        for v in BOTH:
            x = .027*v
            arm.box((x, .314, .678), (.025, .157, .007), "black")
            arm.box((x, .319, .722), (.014, .029, .098), "steel", .004)
            arm.cyl((x, .319, .775), .026, .051, "rubber", X, n=16, bevel=.007)
            arm.cyl((v*.055, .319, .775), .017, .009, "paint", X, n=12)


def build(k):
    helm(Part(k))
    k.group("Seat")
    f = Part(k, (0, 3.62, 0))
    pedestal(f)
    back = upholstery(f)
    rear_frame(back)
    headrest(back)
    shoulder_straps(back)
    for s in BOTH:
        controls(f, s)
