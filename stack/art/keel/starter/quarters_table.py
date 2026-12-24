"""The folding work console, locking saddle and retained personal kit."""

from math import atan2, cos, hypot, pi, sin, tau

from cabin_parts import BOTH, Part, X, Y, cushion, oval, pull, surface
from shell_deck import machined

TABLE = (-1.392, -1.858, .74)


def _locker(f):
    f.box((0, 0, .045), (.386, .459, .09), 'basalt', .009, .02)
    f.box((0, 0, .966), (.423, .486, 1.796), 'enamel', .013, .028)
    f.box((0, 0, 1.856), (.433, .492, .037), 'anodised', .006, .022)
    face = f.at((.212, 0, .943), pitch=pi / 2, yaw=pi / 2)
    face.box((0, 0, 0), (.421, 1.644, .018), 'black', .005, .02)
    for h, z in ((.31, -.655), (1.289, .162)):
        door = face.at((0, z, .017))
        door.box((0, 0, 0), (.402, h, .029), 'enamel', .007, .017)
        for s in BOTH:
            door.box((.177, s * (h * .5 - .067), .016), (.053, .079, .024),
                     'anodised', .004)
        if h < .4:
            pull(door.at((0, 0, .016)), .136, depth=.041)
        else:
            pull(door.at((-.136, -.148, .016), yaw=pi / 2), .165, depth=.041)
            for i in range(5):
                y = .329 + .039 * i
                door.box((0, y, .017), (.238, .028, .009), 'black', .003)
                door.at((0, y + .008, .022), pitch=-.34).box((0, 0, 0), (.249, .02, .011),
                                                               'panel', .003)
            door.box((0, .206, .017), (.144, .066, .011), 'anodised', .003)
            door.box((0, .206, .024), (.112, .041, .005), 'welt')


def _lamp(f):
    """Articulated flat lamp, shielded from the seated operator."""
    f.box((-.128, 0, -.018), (.192, .164, .04), 'gunmetal', .008, .026)
    for s in BOTH:
        f.cyl((-.11, s*.072, -.063), .04, .04, 'anodised', Y)
        f.cyl((-.11, s*.093, -.063), .019, .009, 'brass', Y)
        f.at((-.052, s*.062, -.117), roll=.734).box((0, 0, 0), (.182, .027, .034),
                                                   'panel', .006)
    f.cyl((.017, 0, -.164), .031, .189, 'basalt', Y)
    f.box((.017, 0, -.187), (.159, .424, .064), 'anodised', .009, .049)
    f.box((.016, 0, -.216), (.136, .393, .027), 'black', .005, .033)
    f.box((.018, 0, -.231), (.084, .331, .013), 'filament', .004, .018)
    for s in BOTH:
        f.box((.017, s*.18, -.219), (.165, .031, .034), 'agedCopper', .006)
        f.cyl((.011, s*.098, -.164), .022, .014, 'brass', Y)
    f.k.light(f.point((.03, .004, -.286)), 'ffc37e', 6.3, radius=.163)


def _storage(f):
    f.box((0, 0, .044), (.309, 1.147, .088), 'basalt', .009, .032)
    f.box((0, 0, .382), (.325, 1.194, .617), 'enamel', .011, .024)
    f.box((0, 0, .71), (.345, 1.208, .053), 'anodised', .009)
    f.box((-.152, 0, 1.276), (.05, 1.208, 1.171), 'basalt', .008)
    panel = f.at((.164, 0, .311), pitch=pi / 2, yaw=pi / 2)
    panel.box((0, 0, .008), (.639, .342, .024), 'gunmetal', .006, .022)
    for i in range(4):
        panel.box((0, .054 * (i - 1.5), .021), (.423, .022, .012), 'black', .003)
    for s in BOTH:
        f.box((-.025, s * .576, 1.297), (.289, .048, 1.141), 'enamel', .008)
        f.box((.023, s * .576, 1.393), (.295, .051, .038), 'anodised', .006)
    for z in (1.465, 1.849):
        f.box((.005, 0, z), (.35, 1.196, .042), 'enamel', .006)
        f.box((.18, 0, z), (.013, 1.196, .031), 'anodised', .003)
    f.box((.047, -.102, 1.657), (.243, .033, .36), 'enamel', .004)
    f.box((.012, .227, 1.653), (.303, .595, .338), 'enamel', .008)
    f.box((.161, .227, 1.656), (.032, .575, .296), 'gunmetal', .006)
    pull(f.at((.179, .227, 1.596), pitch=pi / 2, yaw=pi / 2), .158, depth=.037)
    # The retaining rail also secures three technical manuals in transit.
    for i, (h, mat) in enumerate(((.253, 'oxblood'), (.222, 'canvas'), (.272, 'webbing'))):
        y = -.484 + .08 * i
        f.box((.023, y, 1.486 + h * .5), (.201, .074, h), mat, .006)
        f.box((.123, y, 1.459 + h), (.005, .069, .013), 'welt')
    f.cyl((.15, -.341, 1.571), .009, .473, 'brass', Y, n=10)
    # Grid power and two covered connectors high on the backplate.
    feed = f.at((-.113, -.274, 1.122), pitch=pi/2, yaw=pi/2)
    feed.box((0, 0, 0), (.426, .163, .034), 'anodised', .006, .031)
    feed.box((0, 0, .022), (.384, .122, .021), 'basalt', .004, .02)
    for x in (-.12, -.028):
        feed.cyl((x, 0, .038), .037, .032, 'panel', n=12)
        feed.cyl((x, 0, .056), .024, .009, 'black', n=10)
        feed.box((x, 0, .063), (.024, .005, .006), 'brass')
    feed.box((.106, .009, .034), (.091, .055, .009), 'screen', .002)
    for i in range(4):
        feed.mark((.078+i*.019, .009, .04), .011, .02, 'phosphor' if i < 3 else 'panel')
    _lamp(f.at((.28, .122, 1.445)))


def _board(f):
    # The hinge-side corners stay square. The free corners are relieved to
    # clear a crew member's thighs and leave room for two recessed catches.
    def outline(d):
        return [(-.342+d, -.45+d), (-.309+d, -.489+d), (.235-d, -.489+d),
                (.348-d, -.381+d), (.348-d, .381-d), (.235-d, .489-d),
                (-.309+d, .489-d), (-.342+d, .45-d)]

    rows = [[(x, y, z) for x,y in outline(d)] for z,d in (
        (-.076, .05), (-.047, 0), (-.017, 0), (-.009, .009))]
    surface(f, rows, 'gunmetal', smooth=False, bevel=.004)
    surface(f, [[(x, y, z) for x,y in outline(d)] for z,d in
                ((-.014, .006), (-.004, .013), (-.004, .031))],
            'anodised', caps=False, smooth=False)

    # Two flush magnetic sockets on the rear edge. The entire front half
    # remains an uninterrupted surface for writing and the other two cups.
    x, y, z = TABLE
    holes = []
    for dy in (-.302, .298):
        holes.append([(x-.158+.069*cos(i*tau/20), y+dy+.069*sin(i*tau/20))
                      for i in range(20)])
        f.cyl((-.158, dy, -.007), .067, .012, 'anodised', n=20)
        f.cyl((-.158, dy, -.004), .056, .008, 'basalt', n=20, bevel=.001)
    # A keyed, replaceable anti-static pad nests in the alloy lid. The rear
    # tongue leaves both vessel locks accessible when the pad is fitted.
    pad = [(-.249,-.158), (-.204,-.202), (-.083,-.202), (-.05,-.235),
           (-.05,-.327), (.011,-.382), (.188,-.382), (.273,-.298),
           (.273,.298), (.188,.382), (.011,.382), (-.05,.327),
           (-.05,.235), (-.083,.202), (-.204,.202), (-.249,.158)]
    holes.append([(x+a, y+b) for a,b in pad])
    f.k.panel([(x+.988*a, y+.988*b) for a,b in pad], z-.018, z, 'writingPad', bevel=.002)
    for s in BOTH:
        for a, b in ((-.275,.373), (.182,.418), (.295,.161)):
            holes.append([(x+a+.012*cos(i*pi/4), y+s*b+.012*sin(i*pi/4)) for i in range(8)])
            f.cyl((a,s*b,-.008), .011, .015, 'panel', n=8)
            f.cyl((a,s*b,-.001), .004, .0016, 'black', n=6)
    machined(f.k, [(x+a, y+b) for a,b in outline(.028)], holes, z-.014, z, 'desk', .002)
    for s in BOTH:
        f.box((.044, s*.468, -.029), (.254, .041, .028), 'basalt', .005, .009)
        f.box((.044, s*.483, -.029), (.089, .022, .016), 'brass', .003)
        f.box((.325, s*.291, -.036), (.041, .107, .038), 'rubber', .005, .017)
        f.box((.347, s*.291, -.036), (.008, .048, .012), 'phosphor', .002)
        f.cyl((-.325, s*.469, -.041), .038, .042, 'panel', Y, n=12)
        f.cyl((-.325, s*.49, -.041), .02, .007, 'brass', Y, n=8)
    f.box((.342, 0, -.038), (.023, .349, .039), 'basalt', .005, .009)
    f.box((.355, 0, -.039), (.011, .178, .018), 'anodised', .004, .005)


def _brace(f, s):
    """Twin locking knee links and a gas spring under the cantilever."""
    u = .408*s
    f.box((-.365, u, -.265), (.045, .138, .495), 'gunmetal', .006, .018)
    f.box((-.334, u, -.269), (.036, .072, .407), 'anodised', .007)
    f.box((-.036, u, -.079), (.547, .075, .047), 'panel', .007, .014)
    # A double clevis carries the outboard bearing of each moving arm.
    pivots = [(-.322, -.406), (-.096, -.217), (.202, -.101)]
    for (x, z), (a, b) in zip(pivots, pivots[1:]):
        beam = f.at(((x+a)/2, u, (z+b)/2), roll=-atan2(b-z, a-x))
        length = hypot(b-z, a-x)
        beam.box((0, 0, 0), (length, .049, .066), 'panel', .007)
        beam.box((0, s*.026, 0), (length-.072, .008, .024), 'basalt', .003, .003)
    for x, z in pivots:
        f.cyl((x, u, z), .046, .075, 'basalt', Y, n=12, bevel=.004)
        f.cyl((x, u+s*.04, z), .033, .012, 'panel', Y, n=12)
        f.cyl((x, u+s*.047, z), .016, .008, 'brass', Y, n=6)
    piston = f.at((-.32, u-s*.051, -.299), roll=-.553)
    piston.cyl((.121, 0, 0), .024, .26, 'anodised', X, n=12)
    piston.cyl((.248, 0, 0), .027, .028, 'brass', X, n=12)
    piston.cyl((.315, 0, 0), .013, .128, 'steel', X, n=10)
    piston.cyl((.38, 0, 0), .026, .075, 'gunmetal', Y, n=10)


def _desk(f):
    _board(f)
    f.cyl((-.341, 0, -.036), .026, .912, 'steel', Y, n=16)
    for s in BOTH:
        f.cyl((-.341, s*.363, -.036), .042, .17, 'gunmetal', Y, n=14)
        f.cyl((-.341, s*.439, -.036), .044, .018, 'brass', Y, n=14)
        f.cyl((-.341, s*.456, -.036), .027, .01, 'basalt', Y, n=12)
        _brace(f, s)


def _stool(f):
    """A swivel saddle on a short, deck-locked shock post, clear of the aisle."""
    f.box((0, 0, .021), (.357, .397, .042), 'gunmetal', .008, .066)
    f.box((0, 0, .046), (.307, .35, .018), 'panel', .004, .057)
    for s in BOTH:
        for t in BOTH:
            f.screw(.113*s, .135*t, .056, .017)
    f.spin((0, 0, 0), [(.051,.141),(.071,.142),(.104,.121),(.13,.093),(.158,.085),
                         (.158,.056),(.05,.056)], 'basalt', n=24, closed=True)
    f.cyl((0, 0, .195), .074, .174, 'anodised', n=16)
    f.cyl((0, 0, .288), .042, .132, 'steel', n=16)
    for z in (.152, .169, .186, .203):
        f.cyl((0, 0, z), .079, .011, 'rubber', n=16)
    f.cyl((0, 0, .256), .079, .047, 'gunmetal', n=16, bevel=.004)
    f.cyl((0, 0, .276), .074, .01, 'brass', n=16)
    f.cyl((0, 0, .347), .107, .06, 'basalt', n=16, bevel=.007)
    f.box((0, 0, .378), (.35, .395, .048), 'gunmetal', .009, .071)
    for s in BOTH:
        f.box((.009, s*.184, .395), (.195, .035, .036), 'anodised', .005, .013)
        f.cyl((-.012, .192*s, .384), .018, .031, 'brass', Y, n=10)
    cushion(f, [(0, 0, .394, .167, .179), (0, 0, .407, .181, .196),
                (0, 0, .439, .186, .192), (0, 0, .463, .166, .18),
                (0, 0, .471, .146, .158)], 'oxblood', power=.506, n=24)
    seam = oval(0, 0, .438, .185, .194, power=.506, n=24)
    f.pipe(seam+[seam[0]], .004, 'welt', n=6)


def _flask(f):
    f.spin((0, 0, 0), [(0, .047), (.011, .055), (.201, .055), (.214, .052),
                         (.231, .036), (.251, .033), (.251, .02), (0, .02)],
           'steel', n=20, closed=True)
    f.cyl((0, 0, .108), .056, .143, 'agedCopper', n=20)
    for z in (.033, .184, .241):
        f.cyl((0, 0, z), .058 if z < .2 else .038, .012, 'anodised', n=16)
    f.cyl((0, 0, .271), .039, .051, 'basalt', n=16, bevel=.003)
    f.cyl((0, 0, .297), .029, .004, 'brass', n=16)
    f.pipe([(.023, 0, .262), (.051, 0, .262), (.072, 0, .245),
            (.072, 0, .222), (.053, 0, .212), (.041, 0, .212)], .005, 'brass')


def _mug(f, mat, full):
    f.spin((0, 0, 0), [(0, .039), (.008, .044), (.092, .046),
                         (.1, .045), (.1, .04), (.095, .039), (.01, .038), (.01, .03), (0, .03)],
           mat, n=18, closed=True)
    f.cyl((0, 0, .008), .04, .009, mat, n=16)
    f.ring((0, 0, .098), .044, .0035, 'gunmetal', n=18, m=5)
    f.pipe([(.04, 0, .074), (.061, 0, .076), (.074, 0, .069), (.078, 0, .053),
            (.074, 0, .031), (.061, 0, .022), (.04, 0, .024)], .0065, mat)
    if full:
        f.cyl((0, 0, .077), .0393, .003, 'coffee', n=18)


def _journal(f):
    f.box((0, 0, .014), (.193, .263, .021), 'linen', .003)
    for z in (.003, .027):
        f.box((0, 0, z), (.205, .273, .006), 'leather', .002, .009)
    f.box((-.102, 0, .0145), (.013, .25, .025), 'oxblood', .004)
    f.box((.063, 0, .031), (.013, .273, .004), 'webbing')
    f.box((-.021, -.132, .014), (.017, .051, .004), 'tie')
    f.box((-.025, .059, .03), (.09, .038, .003), 'oxblood')
    stamp = f.at((-.021, -.029, .03))
    stamp.spin((0, 0, 0), [(-.001, .026), (.0007, .026), (.0007, .024), (-.001, .024)],
               'brass', n=20, closed=True)
    stamp.box((0, 0, 0), (.003, .062, .002), 'brass')
    stamp.box((0, 0, 0), (.053, .003, .0017), 'brass')
    f.cyl((.121, .013, .006), .005, .18, 'brass', Y, n=8)
    for v in (-.069, .078):
        f.cyl((.121, v, .006), .006, .017 if v < 0 else .049, 'basalt', Y, n=8)


def build(k):
    k.finish('writingPad', '414345', metal=.11, rough=.73, kind='rubber')
    k.group('Nook')
    _locker(Part(k, (-1.879, -2.733, 0)))
    _storage(Part(k, (-1.92, TABLE[1], 0)))
    k.group('Table')
    f = Part(k, TABLE)
    _desk(f)
    _stool(Part(k, (-.887, -1.816, 0)))
    k.group('Keepsakes')
    _journal(f.at((.082, -.035, 0), yaw=-.187))
    _flask(f.at((-.202, -.293, 0), yaw=.823))
    _mug(f.at((.127, -.307, 0), yaw=.014), 'ivory', False)
    _mug(f.at((-.136, .217, 0), yaw=.54), 'ivory', True)
