"""Short mating sleeve for a dry fit on any of the three 01 openings."""

from math import cos, pi, sin, tau

from drives import Mount


def _liner(h):
    # The heel seats against the flat web beyond its 1.104 m circular cut.
    # The same two captive seals as the hull preserve the 2.10 m clear bore.
    h.band([(0, 1.113), (.024, 1.113), (.03, 1.082), (.683, 1.082),
            (.694, 1.068), (.679, 1.054), (.014, 1.054), (0, 1.063)], 'armor', n=96)
    for d in (.042, .651):
        h.seal(d)
    for d in (.083, .593):
        h.band([(d, 1.066), (d + .024, 1.066), (d + .024, 1.052),
                (d, 1.052)], 'steel', n=96)
    for a in (pi / 2, -pi / 2):
        h.sector(a, .208, [(.529, 1.059), (.551, 1.059),
                           (.551, 1.052), (.529, 1.052)], 'amber', steps=5)


def _bellows(h):
    # A flexible outer dust seal runs between the two hard ends. The stay
    # rods share one pitch circle and terminate in the two clamp shoes.
    folds = []
    for i in range(5):
        d = .148 + i * .082
        folds.extend([(d, 1.085), (d + .018, 1.097),
                      (d + .043, 1.097), (d + .061, 1.085)])
    h.band([(.117, 1.085), *folds, (.598, 1.085), (.598, 1.076), (.117, 1.076)],
           'rubber', n=64)
    for a in (i * tau / 12 for i in range(12)):
        h.disk((1.106 * sin(a), 1.106 * cos(a), .355), .009, .514, 'steel', n=8)
        for d in (.115, .594):
            h.saddle(a, 1.1, d, (.084, .031, .068), 'panel', .005)
            h.radial(a, 1.115, d, .012, .006, 'brass', n=6)


def _register(h):
    h.band([(.016, 1.099), (.036, 1.117), (.088, 1.117),
            (.122, 1.089), (.122, 1.076), (.016, 1.076)], 'panel')
    h.band([(.043, 1.118), (.072, 1.118), (.072, 1.109), (.043, 1.109)], 'paint')
    h.band([(.588, 1.09), (.622, 1.116), (.692, 1.116), (.705, 1.106),
            (.705, 1.066), (.683, 1.054), (.588, 1.078)], 'steel', n=96)
    h.band([(.633, 1.118), (.675, 1.118), (.675, 1.106), (.633, 1.106)], 'paint')
    for i in range(16):
        a = (i + .5) * tau / 16
        h.stud((1.085 * sin(a), 1.085 * cos(a), .705), .012, 'basalt')
    for i in range(4):
        a = i * pi / 2
        h.saddle(a, 1.085, .711, (.107, .033, .013), 'armor', .003)
        h.saddle(a, 1.085, .718, (.011, .03, .004), 'ink')


def build(k):
    """From port fit, yaw 180° for starboard or +90° then move Y by −3.6 m for aft."""
    k.group('Gauge')
    h = Mount(k, (-2.4, 0, 1.14), (0, -1))
    _liner(h)
    _bellows(h)
    _register(h)
