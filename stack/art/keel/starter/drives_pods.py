"""The matched detachable thrust units and the sockets that stay on the ship."""

from math import cos, pi, sin, tau


def _backplate(h, side):
    # The stern chamfer starts 23 cm outboard of the thrust axis. This shim
    # carries the outer guide back to the raked hull instead of floating in space.
    corners = [(.19, .016), (.48, .016), (.48, -.275), (.19, -.012)]
    footprint = [h.point(side * u, 0, d)[:2] for u, d in corners]
    h.k.panel(footprint, -.149, 1.233, 'armor', bevel=.008)
    h.block((0, .021, .029), (.978, 1.616, .081), 'basalt', .009, .117)
    h.block((0, .021, .078), (.94, 1.572, .03), 'panel', .006, .105)
    h.disk((0, 0, .101), .406, .055, 'armor', n=32, bevel=.009)
    h.disk((0, 0, .131), .355, .025, 'black', n=40)
    h.disk((0, 0, .146), .291, .029, 'steel', n=16, bevel=.009)
    h.disk((0, 0, .16), .224, .013, 'basalt', n=24)
    for i in range(8):
        a = tau * (i + .5) / 8
        h.stud((.379 * sin(a), .379 * cos(a), .129), .018, 'brass')

    for s in (-1, 1):
        h.block((s * .413, .012, .12), (.111, 1.295, .093), 'armor', .009, .031)
        h.block((s * .413, .012, .171), (.056, 1.138, .019), 'basalt', .004, .013)
        for v in (-.5, .527):
            h.stud((s * .413, v, .18), .019)
        for v in (-.592, .626):
            h.disk((s * .259, v, .119), .092, .067, 'armor', n=12, bevel=.006)
            h.disk((s * .259, v, .155), .064, .037, 'brass', n=8)
            h.disk((s * .259, v, .177), .044, .012, 'black', n=12)

    for s in (-1, 1):
        h.block((0, s * .679, .118), (.352, .211, .088), 'armor', .012, .03)
        for u in (-.134, .134):
            h.block((u, s * .68, .231), (.065, .159, .212), 'steel', .008, .013)
            h.stud((u, s * .679, .339), .017, 'basalt')


def _latches(h):
    # The yokes pivot on horizontal cross-pins at the ends of the fixed guides.
    for s in (-1, 1):
        h.block((0, s * .663, .539), (.187, .126, .645), 'armor', .014, .022)
        h.block((0, s * .703, .46), (.111, .055, .267), 'basalt', .004)
        h.block((0, s * .733, .454), (.054, .017, .203), 'brass', .003)
        for d, span in ((.286, .351), (.693, .286)):
            h.k.cyl(h.point(0, s * .667, d), .053, span, 'basalt',
                    axis=(1, 0, 0), n=12, bevel=.005)
            for u in (-span / 2, span / 2):
                h.k.cyl(h.point(u, s * .667, d), .037, .022, 'brass',
                        axis=(1, 0, 0), n=6)
        h.block((0, s * .628, .758), (.249, .176, .223), 'panel', .012, .028)
        h.block((0, s * .716, .759), (.202, .039, .153), 'armor', .006)
        h.block((0, s * .741, .785), (.148, .021, .039), 'paint', .003)
        for u in (-.077, .077):
            h.k.cyl(h.point(u, s * .737, .721), .017, .016, 'steel', n=6)
            h.stud((u, s * .664, .871), .015, 'brass')
        for u in (-.065, .065):
            h.block((u, s * .72, .49), (.024, .023, .252), 'steel', .004)
        h.block((0, s * .732, .335), (.112, .045, .043), 'panel', .006)
        h.block((0, s * .753, .333), (.058, .011, .027), 'basalt', .003)


def _supply(h, side):
    for s in (-1, 1):
        # Shrouded power cable inboard, copper propellant feed outboard.
        material = 'copper' if side == s else 'rubber'
        u = .259 * s
        for v in (-.592, .626):
            sense = 1 if v > 0 else -1
            track = [(v, .166), (v, .38), (v + .025 * sense, .428),
                     (v + .052 * sense, .475), (v + .052 * sense, .556),
                     (v + .044 * sense, .594), (v + .015 * sense, .623),
                     (v - .022 * sense, .631), (.465 * sense, .631)]
            h.k.pipe([h.point(u, height, d) for height, d in track], .035, material, n=10)
            for d, r, length, finish in ((.196, .054, .042, 'steel'),
                                          (.26, .047, .083, 'armor'),
                                          (.307, .05, .024, 'brass'),
                                          (.505, .044, .026, 'steel')):
                z = v if d < .45 else v + .052 * sense
                h.disk((u, z, d), r, length, finish, n=10)
            h.k.cyl(h.point(u, .542 * sense, .631), .063, .092, 'armor', n=8)
            h.k.cyl(h.point(u, .59 * sense, .631), .05, .029, 'brass', n=10)
            # Feed clamp returns to a lug on the yoke.
            h.block((s * .165, v + .019 * sense, .506), (.171, .038, .052), 'armor', .005)
            h.k.cyl(h.point(s * .194, v + .042 * sense, .506), .014, .018, 'steel', n=6)


def _compressor(h):
    # The attachment drum is narrow enough to withdraw straight down the guides.
    h.band([(.123, .287), (.157, .346), (.24, .362), (.304, .402),
            (.382, .488), (.49, .527), (.552, .567), (.569, .591),
            (.831, .609), (.893, .628), (1.151, .615), (1.151, .277),
            (.123, .277)], 'basalt')
    h.band([(.194, .378), (.208, .4), (.232, .4), (.245, .38),
            (.245, .34), (.194, .34)], 'steel')
    for d, r in ((.312, .435), (.364, .484), (.418, .519), (.476, .546)):
        h.band([(d, r), (d + .024, r), (d + .024, r - .063),
                (d, r - .063)], 'armor', n=48)
    h.band([(.523, .559), (.58, .62), (.612, .62), (.612, .577),
            (.523, .534)], 'panel')
    for i in range(12):
        a = tau * i / 12
        h.sector(a, tau / 12 - .018,
                 [(.622, .613), (.637, .621), (.793, .634), (.806, .626),
                  (.806, .588), (.622, .577)], 'armor' if i % 2 == 0 else 'panel')
        h.radial(a, .638, .744, .016, .019, 'brass', n=6)
        if i % 3:
            h.saddle(a, .546, .476, (.068, .04, .14), 'steel', .004)
            h.radial(a, .569, .503, .014, .014, 'basalt', n=6)
    h.band([(.816, .637), (.827, .647), (.862, .647), (.873, .637),
            (.873, .589), (.816, .589)], 'steel')
    h.band([(.884, .645), (.895, .659), (.937, .659), (.948, .645),
            (.948, .615), (.884, .615)], 'armor')


def _service_belt(h):
    # Broad shoulders, one high-visibility retaining band, a dark gap on either
    # side of it and a protected run light. The barrel narrows behind this band.
    h.band([(.964, .648), (.976, .653), (1.097, .653), (1.109, .648),
            (1.109, .598), (.964, .598)], 'paint')
    h.band([(1.123, .63), (1.131, .639), (1.159, .639),
            (1.169, .619), (1.169, .579), (1.123, .579)], 'armor')
    for i in range(16):
        a = (i + .5) * tau / 16
        h.radial(a, .653, 1.038, .02, .009, 'armor', n=10)
        h.radial(a, .66, 1.038, .013, .012, 'steel', n=6)
        h.radial(a, .649, .841, .012, .016, 'brass', n=6)
        if i % 2 == 0:
            h.saddle(a + pi / 16, .654, 1.037, (.009, .006, .137), 'basalt')
    for a in (0, pi):
        h.saddle(a, .642, 1.037, (.236, .031, .104), 'armor', .006)
        h.saddle(a, .659, 1.037, (.151, .016, .035), 'amber', .005)
    for a in (pi / 2, -pi / 2):
        h.saddle(a, .628, .912, (.138, .058, .213), 'armor', .009)
        h.radial(a, .655, .915, .052, .018, 'steel', n=8)
        h.radial(a, .664, .915, .034, .008, 'black', n=6)


def _heat_shield(h):
    h.band([(1.117, .612), (1.18, .599), (1.484, .572), (1.528, .55),
            (1.582, .55), (1.761, .512), (1.794, .498),
            (1.794, .428), (1.117, .249)], 'basalt')
    # Replaceable shingled heat plates. The small undercut at the corners lets
    # the continuous dark liner show between them without opening the chamber.
    for i in range(12):
        a = tau * i / 12
        h.sector(a, tau / 12 - .01,
                 [(1.17, .61), (1.181, .617), (1.45, .597),
                  (1.47, .584), (1.47, .559), (1.17, .59)],
                 'armor' if i % 3 else 'podAnnealed')
        for offset in (-.188, .188):
            h.radial(a + offset, .613, 1.211, .019, .008, 'basalt', n=10)
            h.radial(a + offset, .619, 1.211, .013, .015, 'steel', n=6)
            h.radial(a + offset, .601, 1.425, .014, .014, 'brass', n=6)
    h.band([(1.478, .586), (1.487, .596), (1.533, .596), (1.548, .583),
            (1.548, .539), (1.478, .539)], 'panel')
    for i in range(16):
        a = tau * i / 16
        h.sector(a, tau / 16 - .013,
                 [(1.552, .569), (1.578, .573), (1.679, .56),
                  (1.782, .521), (1.797, .499), (1.794, .488),
                  (1.552, .534)], 'podAnnealed' if i % 2 == 0 else 'armor', steps=4)
        h.radial(a, .576, 1.588, .014, .015, 'steel', n=6)
        if i % 4 == 2:
            h.sector(a, .095, [(1.642, .576), (1.698, .565), (1.755, .544),
                               (1.755, .513), (1.642, .553)], 'brass', steps=2)
            h.radial(a, .573, 1.67, .012, .012, 'basalt', n=6)
        h.disk((.461 * sin(a), .461 * cos(a), 1.848), .009, .004, 'steel', n=6)
    h.band([(1.79, .506), (1.804, .51), (1.841, .496), (1.847, .482),
            (1.847, .439), (1.839, .43), (1.79, .43)], 'steel')
    h.band([(1.848, .473), (1.848, .452), (1.845, .452), (1.845, .473)], 'basalt')


def _stator(h, side):
    h.disk((0, 0, 1.278), .291, .048, 'basalt', n=48)
    h.disk((0, 0, 1.303), .247, .009, 'plasma', n=40)
    # Swept vanes join the hub to the chamber. A twist in both radius and depth
    # leaves glimpses of the ionising plate between the individual blades.
    for i in range(18):
        a = tau * i / 18
        loops = []
        for edge in (-.034, .034):
            section = [(1.308, .254, .18), (1.373, .254, .31),
                       (1.389, .164, .19), (1.385, .071, .02),
                       (1.309, .071, -.107), (1.308, .164, .05)]
            loops.append([h.polar(a + edge + side * twist, r, d) for d, r, twist in section])
        h.sweep(loops, 'podAnnealed', capped=True)
    h.band([(1.303, .091), (1.379, .094), (1.434, .071),
            (1.458, .041), (1.458, .029), (1.303, .029)], 'steel', n=32)
    h.disk((0, 0, 1.452), .032, .016, 'plasma', n=24)


def _nozzle(h, side):
    _stator(h, side)
    h.band([(1.283, .317), (1.572, .407), (1.807, .469), (1.827, .431),
            (1.823, .425), (1.666, .387), (1.501, .334),
            (1.392, .266), (1.357, .247), (1.283, .246)], 'podLiner')
    # Staggered cooling ribs in the divergent cone catch the blue source
    # physically. Only narrow expansion joints and the throat are emissive.
    for d, r, width, material in ((1.363, .245, .027, 'plasma'),
                                  (1.487, .317, .017, 'podIon'),
                                  (1.565, .337, .021, 'steel'),
                                  (1.648, .366, .021, 'podLiner'),
                                  (1.703, .392, .014, 'podIon'),
                                  (1.775, .407, .021, 'steel')):
        h.band([(d, r + .026), (d + width, r + .026),
                (d + width, r + .006), (d, r)], material, n=48)
    for i in range(40):
        # Corrugations run with the gas flow, below the circumferential ribs.
        h.sector(tau * i / 40, .056,
                 [(1.56, .368), (1.68, .411), (1.814, .441),
                  (1.814, .418), (1.68, .386), (1.56, .348)],
                 'podLiner', steps=1)
    h.k.light(h.point(0, 0, 1.681), '157dff', 25, radius=.147)


def build_pod(h, side, tag):
    h.k.group('AftWall')
    _backplate(h, side)
    h.k.group('Engine' + tag)
    _supply(h, side)
    _latches(h)
    _compressor(h)
    _service_belt(h)
    _heat_shield(h)
    _nozzle(h, side)
