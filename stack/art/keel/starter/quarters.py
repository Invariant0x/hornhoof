"""Port-side sleeping recess, writing desk and secured personal effects for 01."""

from math import pi

import quarters_bunk
import quarters_table
from cabin_parts import BOTH, Part, X, Y, cushion, surface


def _bearing(f, s):
    # The fixed bearing surrounds a 34 mm radius shaft on the moving bed.
    # The short outboard toe takes the load when the bed is lowered.
    cheek = f.at((0, s * 1.095, 0), pitch=pi / 2)
    outline = [(-.353, .034), (.116, .034), (.522, .294), (.522, .369),
               (.151, .427), (.083, .552), (.06, 1.414), (-.018, 1.511), (-.353, 1.511)]
    surface(cheek, [[(x, z, d) for x, z in outline] for d in (-.026, .026)],
            'enamel', smooth=False, bevel=.006)
    f.box((-.104, s * 1.084, .027), (.512, .089, .054), 'gunmetal', .007, .016)
    f.box((.457, s * 1.038, .347), (.109, .112, .055), 'panel', .006)
    f.box((.457, s * 1.011, .38), (.091, .067, .0178), 'rubber', .003)
    f.spin((0, s * 1.063, quarters_bunk.AXLE[2]),
           [(-.014, .095), (.002, .095), (.013, .082), (.013, .038), (-.014, .038)],
           'anodised', axis=(0, -s, 0), n=20, closed=True)
    f.cyl((0, s * 1.121, .438), .071, .013, 'brass', Y, n=12)
    f.cyl((0, s * 1.126, .438), .042, .006, 'basalt', Y, n=8)
    f.cyl((.078, s * 1.094, .529), .035, .053, 'brass', X, n=10)
    f.cyl((.119, s * 1.094, .529), .026, .037, 'gunmetal', X, n=10)
    f.cyl((.141, s * 1.094, .529), .017, .012, 'paint', X, n=10)
    f.box((.061, s * 1.095, .974), (.035, .058, .872), 'anodised', .006)
    for z in (.643, 1.308):
        f.cyl((.079, s * 1.095, z), .014, .01, 'brass', X, n=6)


def _reading_light(f):
    # A captive globe below the reflector, protected by three brass stays.
    f.cyl((0, 0, -.018), .078, .045, 'basalt', n=16)
    f.spin((0, 0, 0), [(-.086, .105), (-.074, .107), (-.042, .074),
                         (-.035, .048), (-.035, .038), (-.084, .092)],
           'agedCopper', n=20, closed=True)
    f.cyl((0, 0, -.06), .035, .044, 'agedCopper', n=12)
    f.cyl((0, 0, -.123), .046, .091, 'lamp', n=14)
    for x, y in ((.034, .052), (.034, -.052), (-.058, 0)):
        f.cyl((x, y, -.118), .005, .126, 'brass', n=6)
    f.cyl((0, 0, -.176), .068, .022, 'brass', n=16)
    f.cyl((0, 0, -.19), .049, .008, 'gunmetal', n=12)
    f.k.light(f.point((.093, .003, -.216)), 'ffb15e', 5.6, radius=.114)


def _folded_clothes(f):
    for i, mat in enumerate(('canvas', 'webbing', 'woolTrim')):
        p = f.at((.004 * i, -.006 * i, .054 * i), yaw=.041 * i - .027)
        cushion(p, [(0, 0, 0, .113, .166), (0, 0, .018, .136, .197),
                    (0, 0, .042, .137, .194), (0, 0, .057, .119, .176)],
                mat, power=.28, n=20)
        p.box((.136, .012, .025), (.008, .229, .009), 'welt', .002)
    f.cyl((-.079, 0, .1655), .045, .006, 'berthPad', n=16)
    f.ring((-.079, 0, .1705), .043, .006, 'woolTrim', n=16, m=5)
    for s in BOTH:
        sleeve = f.at((0, s * .096, .161), yaw=s * .17)
        cushion(sleeve, [(0, 0, 0, .091, .046), (0, 0, .013, .11, .056),
                         (0, 0, .022, .098, .049)], 'woolTrim', power=.32, n=16)


def _recess(k):
    x, y, _ = quarters_bunk.AXLE
    f = Part(k, (x, y, 0))
    f.box((-.347, 0, .768), (.031, 2.198, 1.49), 'basalt', .007)
    f.box((-.326, 0, .856), (.019, 2.102, 1.128), 'berthPad', .008)
    f.box((-.258, 0, .07), (.197, 2.182, .14), 'enamel', .008)
    for s in BOTH:
        _bearing(f, s)
        f.box((-.308, s * 1.041, .822), (.048, .044, 1.241), 'anodised', .006)
        for z in (.36, 1.318):
            f.cyl((-.281, s * 1.041, z), .012, .014, 'brass', X, n=6)
    f.box((-.14, 0, 1.505), (.44, 2.235, .058), 'enamel', .009, .025)
    f.box((.081, 0, 1.5), (.016, 2.136, .041), 'anodised', .004)
    f.box((-.337, 0, 1.636), (.039, 2.161, .223), 'gunmetal', .007)
    for v in (-1.018, -.327, .358, 1.018):
        f.cyl((.021, v, 1.572), .011, .11, 'brass', n=8)
    f.cyl((.021, 0, 1.626), .011, 2.068, 'anodised', Y, n=10)
    _folded_clothes(f.at((-.143, -.72, 1.534)))
    _reading_light(f.at((-.073, .717, 1.477)))


def build(k):
    k.finish('desk', '6E6D66', metal=.48, rough=.52)
    k.finish('quilt', '837C69', metal=.01, rough=.93, kind='fabric')
    k.finish('seam', '574E42', metal=.01, rough=.91, kind='fabric')
    k.finish('coffee', '341F16', metal=.03, rough=.15)
    k.finish('woolTrim', '6D5940', metal=.02, rough=.89, kind='fabric')
    k.finish('berthPad', '42423E', metal=.03, rough=.78, kind='leather')
    k.group('Nook')
    _recess(k)
    quarters_bunk.build(k)
    quarters_table.build(k)
