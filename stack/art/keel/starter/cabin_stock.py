"""Starboard cargo cradle and its quick-access rescue shelf."""

from math import pi

from cabin_parts import BOTH, X, Y, Part, band, buckle, cushion, meter, oval, pull, surface


def tiedown(f):
    # A single continuous web on each side, down to the cleats on the cargo skid.
    path = [(-.563, .09), (-.554, .122), (-.516, .529), (-.509, .61),
            (-.495, .642), (-.465, .659)]
    path += [(-y, z) for y, z in reversed(path)]
    band(f, [(0, y, z) for y, z in path], .076, .009, "tie")
    for s in BOTH:
        f.pipe([(.03*s, y, z+.0045) for y, z in path], .0015, "welt", n=5)
        f.box((0, .55*s, .093), (.148, .095, .049), "gunmetal", .009, .019)
        f.cyl((0, .563*s, .12), .014, .122, "steel", X, n=10)
        buckle(f.at((0, s*.277, .666)), .086, .084)
        f.box((0, s*.277, .678), (.062, .047, .018), "brass", .003)
    f.box((0, -.039, .664), (.095, .121, .011), "webbing", .004)


def freight(f):
    f.box((0, 0, .046), (.974, 1.214, .092), "gunmetal", .011, .063)
    f.box((0, 0, .28), (.854, .966, .424), "basalt", .037, .066)
    f.box((0, 0, .46), (.853, .968, .052), "panel", .009, .068)
    f.box((0, 0, .498), (.837, .943, .042), "rubber", .009, .077)
    f.box((0, 0, .576), (.871, 1.009, .155), "gunmetal", .038, .063)
    f.box((0, 0, .65), (.632, .755, .011), "basalt", .004, .049)
    for s in BOTH:
        tiedown(f.at((s*.203, 0, 0)))
        end = f.at((0, .477*s, .283), pitch=pi/2, yaw=pi if s > 0 else 0)
        end.box((0, 0, 0), (.277, .184, .026), "panel", .008, .037)
        end.box((0, 0, .011), (.239, .148, .015), "black", .004, .023)
        pull(end.at((0, 0, .019)), .154, depth=.04)
        side = f.at((s*.422, 0, .297), pitch=pi/2, yaw=s*pi/2)
        side.box((0, 0, 0), (.745, .272, .026), "gunmetal", .006, .022)
        for t in BOTH:
            post = f.at((s*.368, .407*t, 0))
            post.box((0, 0, .32), (.121, .167, .409), "gunmetal", .022, .033)
            post.box((0, 0, .572), (.134, .178, .162), "rubber", .015, .046)
            post.box((0, 0, .508), (.138, .165, .023), "brass", .009, .032)
            post.screw(.078*s, .119*t, .092, .018)
            clip = side.at((.278*t, .168, .023))
            clip.box((0, 0, 0), (.097, .189, .052), "basalt", .008)
            clip.box((0, 0, .029), (.066, .122, .021), "brass", .007)
            clip.cyl((0, -.029, .038), .012, .089, "steel", X, n=8)
            for i in range(3):
                side.box((t*(.094+.058*i), 0, .012), (.033, .226, .018), "panel", .005, segments=1)
        f.box((0, s*.198, .656), (.264, .179, .016), "panel", .006, .014)
        for y in (-.174, .174):
            f.box((.344*s, y, .654), (.061, .235, .015), "basalt", .005, .008)
            f.box((.344*s, y, .662), (.018, .188, .009), "panel", .003)
        f.box((.443*s, 0, .101), (.081, .124, .045), "panel", .006, .011)
        f.cyl((.443*s, 0, .128), .013, .118, "brass", Y, n=10)
    band(f.at((0, 0, 0), yaw=pi/2), [(0, y, z) for y, z in
         [(-.44, .124), (-.446, .592), (-.43, .639), (-.392, .67),
          (.392, .67), (.43, .639), (.446, .592), (.44, .124)]], .063, .008, "tie")
    f.label("CARGO", (0, -.198, .665), .051, "ink")
    for s in BOTH:
        f.box((.045*s, .196, .665), (.017, .088, .003), "ink")
        for t in BOTH:
            arrow = f.at((.045*s+.012*t, .227, .665), yaw=.79*t)
            arrow.box((0, 0, 0), (.016, .046, .003), "ink")


def extinguisher(f):
    f.cyl((0, 0, .029), .135, .059, "gunmetal", n=18, bevel=.009)
    f.spin((0, 0, 0), [(.039, .101), (.083, .119), (.459, .119), (.504, .11),
                       (.545, .073), (.555, .043)], "red", n=20)
    for z in (.144, .457):
        f.cyl((0, 0, z), .126, .047, "panel", n=18)
        f.box((0, -.125, z), (.061, .019, .06), "brass", .004)
    f.cyl((0, 0, .329), .121, .079, "ivory", n=20)
    f.box((0, -.12, .329), (.054, .007, .066), "red", .003)
    for i in range(3):
        f.box((0, -.125, .311+.015*i), (.036, .006, .004), "ink")
    f.cyl((0, 0, .586), .048, .095, "brass", n=10)
    f.box((.056, 0, .646), (.224, .045, .031), "basalt", .006)
    f.at((.056, 0, .686), roll=-.17).box((0, 0, 0), (.211, .039, .023), "red", .007)
    f.pipe([(-.028, 0, .604), (-.128, 0, .59), (-.166, -.009, .54),
            (-.161, -.029, .29)], .017, "rubber")
    f.cyl((-.161, -.029, .237), .039, .162, "rubber", n=12, r2=.018)
    meter(f.at((0, -.043, .588), pitch=pi/2), .034, 1.13)


def rescue_mark(f, unit):
    outline = [(-1, -3), (1, -3), (1, -1), (3, -1), (3, 1), (1, 1),
               (1, 3), (-1, 3), (-1, 1), (-3, 1), (-3, -1), (-1, -1)]
    surface(f, [[(unit*x, unit*y, d) for x, y in outline] for d in (-.006, .003)],
            "red", smooth=False, bevel=.001)


def cradle(f):
    # Floor stanchions clear the skid. The flight case slides out sideways,
    # leaving the first-aid pack and the fire bottle within reach of the hatch.
    for s in BOTH:
        post = f.at((s*.679, .381, 0))
        post.box((0, 0, .026), (.124, .241, .052), "gunmetal", .007, .019)
        post.box((0, 0, .782), (.077, .096, 1.515), "anodised", .009, .015)
        post.box((0, -.048, .483), (.035, .012, .81), "basalt", .003)
        post.screw(0, -.086, .053, .013)
        post.box((0, 0, 1.507), (.084, .115, .072), "panel", .006)
        post.pipe([(0, -.038, .665), (0, -.038, .706),
                   (0, -.338, .891), (0, -.406, .891)], .026, "steel")
    f.box((0, .406, 1.164), (1.336, .059, .58), "basalt", .009, .028)
    f.box((0, .135, .922), (1.419, .582, .06), "panel", .01, .057)
    f.box((0, .13, .949), (1.253, .516, .021), "rubber", .006, .04)
    f.box((0, -.148, .938), (1.236, .034, .093), "anodised", .008)
    f.cyl((0, .361, 1.45), .017, 1.343, "brass", X, n=12)
    for s in BOTH:
        f.box((s*.652, .352, 1.451), (.076, .068, .072), "panel", .005)
        f.box((s*.389, -.164, .936), (.064, .029, .047), "brass", .005)
    # Two saddle brackets on the after post carry the quick-release bottle.
    f.pipe([(-.542, -.125, .943), (-.542, -.125, 1.029), (-.518, -.125, 1.055),
            (.518, -.125, 1.055), (.542, -.125, 1.029), (.542, -.125, .943)], .012, "brass")
    f.box((.737, .365, .862), (.193, .109, .126), "panel", .009)
    f.box((.782, .211, .876), (.086, .425, .099), "gunmetal", .01)
    f.box((.817, .038, .934), (.127, .073, .612), "panel", .01)
    f.box((.817, -.089, .625), (.256, .285, .042), "gunmetal", .007, .041)
    for z in (.788, 1.101):
        f.box((.817, .038, z), (.189, .106, .047), "anodised", .008, .018)


def rescue(bag):
    cushion(bag, [(0, 0, 0, .266, .169), (0, 0, .039, .319, .21),
                  (0, .007, .179, .341, .222), (0, 0, .261, .339, .219),
                  (0, 0, .295, .326, .206), (0, 0, .323, .343, .217),
                  (0, 0, .466, .331, .213), (0, 0, .498, .307, .182),
                  (0, 0, .514, .211, .103)], "trauma", power=.425, n=28)
    seam = oval(0, 0, .289, .332, .213, power=.425, n=28)
    bag.pipe(seam+seam[:1], .008, "webbing", n=6)
    for s in BOTH:
        x = .19*s
        band(bag, [(x, y, z) for y, z in [(-.184, .012), (-.22, .09), (-.221, .417),
              (-.194, .486), (-.148, .514), (.148, .514), (.194, .486), (.221, .417),
              (.222, .079), (.179, .018)]], .044, .008, "webbing")
        buckle(bag.at((x, -.223, .329), pitch=pi/2), .058, .071)
    bag.box((0, -.213, .385), (.188, .023, .177), "ivory", .008)
    rescue_mark(bag.at((0, -.225, .385), pitch=pi/2), .022)
    bag.box((0, -.024, .516), (.254, .231, .014), "ivory", .006, .028)
    rescue_mark(bag.at((0, -.024, .524)), .025)
    bag.pipe([(-.146, .128, .5), (-.123, .129, .563), (-.088, .129, .572),
              (.088, .129, .572), (.123, .129, .563), (.146, .129, .5)], .015, "webbing")


def build(k):
    skid = Part(k, (1.56, -4.328, 0))
    rack = skid.at((0, 0, 0), yaw=-pi/2)
    k.group("Service")
    cradle(rack)
    k.group("Cargo")
    freight(skid)
    k.group("Emergency")
    rescue(rack.at((-.071, .117, .96)))
    extinguisher(rack.at((.844, -.139, .646), yaw=.39))
