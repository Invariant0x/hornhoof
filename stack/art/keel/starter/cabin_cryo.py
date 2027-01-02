"""The transport archive has its own socket, independent from the pressure wall."""

from math import pi

from cabin_parts import BOTH, X, Part, meter, pull, surface


def vial(f):
    # Small reserve ampoule with an insulated shoulder, crimp seal and witness band.
    f.spin((0, 0, 0), [(-.067, .031), (-.048, .044), (.028, .044),
                       (.052, .036), (.062, .026)], "brine", n=10)
    # Both cut ends terminate in the two opaque headers, with no hidden caps.
    f.spin((0, 0, 0), [(-.113, .037), (-.063, .037)], "steel", n=10)
    f.spin((0, 0, 0), [(.052, .035), (.066, .034), (.114, .034)], "anodised", n=10)
    f.spin((0, 0, 0), [(-.05, .044), (-.038, .045)], "cyan", n=10)


def cradle(f):
    f.box((0, 0, .045), (.974, 2.075, .09), "gunmetal", .015, .13)
    f.box((0, 0, .12), (.868, 1.948, .109), "rubber", .018, .111)
    f.box((0, 0, .29), (.785, 1.759, .312), "basalt", .021, .091)
    f.box((0, 0, .468), (.92, 1.935, .099), "panel", .019, .108)
    for s in BOTH:
        rail = f.at((.394*s, 0, .282), pitch=pi/2, yaw=s*pi/2)
        rail.box((0, 0, 0), (1.518, .237, .026), "gunmetal", .009, .026)
        for i in range(3):
            rail.box((.427*(i-1), 0, .014), (.401, .204, .027), "panel", .009, .016)
            rail.box((.427*(i-1), 0, .029), (.346, .149, .009), "black", .003)
            for j in range(6):
                rail.box((.427*(i-1), .021*(j-2.5), .036), (.308, .011, .011), "gunmetal")
        for t in BOTH:
            leg = f.at((s*.386, .83*t, 0))
            leg.box((0, 0, .253), (.124, .19, .382), "gunmetal", .016, .036)
            leg.box((0, 0, .11), (.167, .242, .073), "panel", .012, .047)
            leg.box((0, 0, .373), (.134, .202, .052), "brass", .007, .029)
            leg.screw(.056*s, .107*t, .091, .016)
    service = f.at((0, -.882, .282), pitch=pi/2)
    service.box((0, 0, 0), (.583, .264, .169), "panel", .012, .028)
    service.box((0, .026, .084), (.306, .152, .012), "basalt", .003, .011)
    service.box((0, .069, .093), (.226, .01, .008), "cyan")
    service.label("-196 C", (0, .008, .092), .074, "ink")
    meter(service.at((.21, .026, .086)), .053, 1.44)
    service.cyl((-.213, 0, .091), .045, .03, "gunmetal", n=12)
    service.cyl((-.213, 0, .118), .034, .026, "brass", n=8)
    service.pipe([(-.213, 0, .133), (-.213, 0, .163), (-.213, -.024, .18),
                  (-.213, -.103, .175), (-.203, -.178, .144), (-.203, -.213, .098)],
                 .017, "rubber")


def cartridge(f):
    axis = (0, 0, 1.14)
    f.spin(axis, [(-.163, .034), (-.133, .041), (-.105, .067), (-.08, .072),
                  (.08, .072), (.105, .067), (.133, .041), (.163, .034)], "brine", axis=X, n=14)
    f.spin(axis, [(-.014, .073), (.014, .073)], "anodised", axis=X, n=14)
    for s in BOTH:
        f.spin(axis, sorted(((s*.102, .068), (s*.115, .06))), "cyan", axis=X, n=14)
        f.spin(axis, sorted(((s*.14, .045), (s*.17, .051), (s*.19, .051))), "steel", axis=X, n=12)
        f.box((s*.203, 0, 1.104), (.045, .119, .139), "anodised", .007)


def flank(f):
    f.box((0, .822, .009), (1.625, .334, .033), "black", .009, .029)
    f.box((0, .816, .023), (1.512, .239, .014), "screen")
    for i in range(8):
        vial(f.at((.191*(i-3.5), .819, .076), pitch=-pi/2))
    for y in (.713, .927):
        f.box((0, y, .063), (1.513, .04, .104), "anodised", .006)
    f.box((0, .814, .134), (1.603, .293, .01), "tealglass", .004)
    for y in (.645, .983):
        f.box((0, y, .083), (1.69, .078, .179), "gunmetal", .013)
        f.box((0, y, .174), (1.599, .037, .014), "brass", .004)
    for i in range(3):
        x = .382*(i-1)
        f.box((x, .827, .149), (.033, .333, .034), "steel", .005)
    f.box((0, .562, .066), (1.657, .106, .15), "basalt", .012)
    f.pipe([(-.711, .568, .105), (-.694, .568, .156), (-.642, .568, .191),
            (.642, .568, .191), (.694, .568, .156), (.711, .568, .105)], .017, "copper")
    for s in BOTH:
        f.box((.373*s, .567, .179), (.044, .059, .076), "panel", .009)
        f.screw(.373*s, .567, .217)


def shoulder(f, s):
    # A pair of continuous rails takes the load. Each latch lines up with a divider.
    rail = f.at((s*.341, 0, 1.12), roll=s*.843)
    rail.box((0, 0, -.021), (.328, 1.656, .079), "gunmetal", .009)
    rail.box((0, 0, .019), (.221, 1.577, .013), "black", .004, .023)
    for t in BOTH:
        rail.box((.134*t, 0, .021), (.025, 1.624, .024), "steel", .004)
        rail.box((.053*t, 0, .027), (.092, 1.528, .025), "anodised", .006, .023)
        rail.box((.053*t, 0, .039), (.037, 1.447, .012), "basalt", .004)
        shoe = rail.at((0, .382*t, .044))
        shoe.box((0, 0, .004), (.291, .113, .036), "panel", .006, .021)
        shoe.box((0, 0, .026), (.184, .079, .02), "basalt", .005)
        shoe.cyl((-.074*s, 0, .039), .019, .094, "steel", axis=(0, 1, 0), n=10)
        shoe.box((0, 0, .048), (.156, .052, .023), "paint", .005)
        for v in BOTH:
            shoe.screw(.119*v, 0, .023, .012)
    f.box((.226*s, 0, 1.246), (.043, 1.681, .066), "gunmetal", .007)
    f.box((.224*s, 0, 1.277), (.013, 1.576, .009), "brass", .003)


def endcap(f, window):
    # A thick, chamfered crash cage slips over the serviceable cold box.
    profile = [(-.337, .494), (.337, .494), (.451, .602), (.451, 1.031),
               (.244, 1.292), (-.244, 1.292), (-.451, 1.031), (-.451, .602)]
    rows = [[(x, y, z) for x, y in profile] for z in (-.067, .066)]
    surface(f, rows, "gunmetal", smooth=False, bevel=.013)
    f.box((0, .864, .064), (.673, .666, .036), "panel", .012, .096)
    f.box((0, .859, .08), (.591, .578, .036), "rubber", .009, .066)
    if window:
        f.box((0, .859, .102), (.556, .54, .019), "screen", .004, .058)
        for i in range(4):
            for j in range(2):
                vial(f.at((.121*(i-1.5), .742+j*.238, .15), pitch=-pi/2))
        for i in range(3):
            f.box((0, .617+.239*i, .136), (.496, .034, .068), "panel", .006)
        f.box((0, .856, .198), (.552, .532, .011), "tealglass", .004, .049)
        for s in BOTH:
            f.box((s*.291, .858, .143), (.047, .574, .155), "gunmetal", .008)
            f.box((0, .858+s*.289, .143), (.56, .049, .152), "gunmetal", .008)
        f.label("CRYO  01", (0, 1.233, .068), .056)
    else:
        f.box((0, .859, .101), (.538, .521, .026), "panel", .009, .071)
        pull(f.at((0, .922, .113)), .298)
        for i in range(6):
            f.box((0, .683+.027*i, .114), (.39, .014, .005), "black")
    for s in BOTH:
        f.box((s*.396, .844, .058), (.077, .367, .069), "basalt", .008, .021)
        pull(f.at((s*.396, .842, .088), yaw=pi/2), .234, "paint", .074)
        for y in (.623, 1.047):
            f.screw(s*.371, y, .067, .014)


def build(k):
    k.group("Cryo")
    k.finish("brine", "62AEB7", metal=.27, rough=.25, glow=.46)
    f = Part(k, (1.545, 2.451, 0))
    cradle(f)
    f.box((0, 0, .781), (.547, 1.81, .547), "gunmetal", .016, .056)
    f.box((0, 0, 1.061), (.42, 1.586, .021), "black", .006, .037)
    for i in range(8):
        cartridge(f.at((0, .191*(i-3.5), 0)))
    f.box((0, 0, 1.241), (.434, 1.631, .015), "tealglass", .006)
    for s in BOTH:
        flank(f.at((.273*s, 0, 0), pitch=pi/2, yaw=s*pi/2))
        shoulder(f, s)
        endcap(f.at((0, s*.854, 0), pitch=pi/2, yaw=pi if s > 0 else 0), window=s < 0)
        f.box((0, s*.854, 1.29), (.383, .098, .014), "brass", .004, .014)
        f.box((0, s*.854, 1.297), (.314, .058, .008), "basalt", .003)
        for t in BOTH:
            f.screw(t*.171, s*.854, 1.298, .009)
    f.label("ARCHIVE", (0, -.854, 1.303), .052)
    f.box((0, .854, 1.303), (.136, .014, .004), "cyan")
    k.light(f.point((-.368, -.283, 1.411)), "74DDFB", 1.8, radius=.29)
