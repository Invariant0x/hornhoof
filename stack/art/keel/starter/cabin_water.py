"""Compact wash station on the port side. Local −Y faces the centre aisle."""

from math import cos, pi, sin

from cabin_parts import BOTH, Part, X, meter, surface
from shell_deck import machined


def rounded(x, y, z, w, h, r, n=3):
    """A flat rectangular section with four circular corners, CCW around +Z."""
    points = []
    for i, (sx, sy) in enumerate(((1, 1), (-1, 1), (-1, -1), (1, -1))):
        u, v = x+sx*(w*.5-r), y+sy*(h*.5-r)
        for j in range(n+1):
            a = (.5*pi)*(i+j/n)
            points.append((u+r*cos(a), v+r*sin(a), z))
    return points


def dispenser(f):
    """Recessed metering head, with the full bowl opening clear for a vessel."""
    f.box((0, .207, 1.328), (.377, .12, .581), "gunmetal", .009, .053)
    f.box((0, .139, 1.336), (.312, .027, .437), "anodised", .006, .022)
    f.box((0, .118, 1.372), (.246, .024, .298), "black", .004, .022)
    f.box((0, .031, 1.317), (.244, .265, .122), "enamel", .009, .045)
    f.box((0, .027, 1.253), (.213, .235, .026), "basalt", .004, .033)
    head = f.at((0, -.037, 1.245))
    head.spin((0, 0, 0), [(-.074, .028), (-.067, .038), (-.036, .038),
                          (-.023, .052), (.004, .052)], "steel", n=16)
    head.cyl((0, 0, -.042), .045, .017, "anodised", n=16)
    head.cyl((0, 0, -.073), .028, .004, "rubber", n=16)
    for s in BOTH:
        f.cyl((s*.113, -.003, 1.32), .039, .042, "basalt", X, n=14)
        f.cyl((s*.134, -.003, 1.32), .024, .009, "brass", X, n=10)
    face = f.at((0, -.105, 1.316), pitch=pi/2)
    face.box((0, 0, 0), (.191, .079, .012), "basalt", .003, .013)
    for i in range(3):
        face.mark((-.061+i*.023, .003, .008), .014, .027, "phosphor" if i < 2 else "panel")
    face.cyl((.055, 0, .019), .024, .03, "brass", n=12)
    face.cyl((.055, 0, .035), .014, .003, "phosphor", n=10)
    # Flexible supply ends at sealed unions on the underside of the overhead unit.
    for s in BOTH:
        x = s*.067
        f.pipe([(x, .039, 1.36), (x, .039, 1.406), (x, .067, 1.452),
                (x, .148, 1.498), (x, .148, 1.689)], .017, "agedCopper" if s<0 else "rubber")
        for y, z in ((.039, 1.392), (.148, 1.608)):
            f.cyl((x, y, z), .024, .037, "anodised", n=8)


def utility_surface(f, contour, opening):
    """Single rim with a real basin opening and three flush retaining seats."""
    def border(loop):
        return [f.point(p)[:2] for p in loop]

    holes = [border(opening)]
    for x, y, r in ((.056,.132,.066), (.846,.132,.066), (.386,.172,.101)):
        holes.append(border([(x+r*cos(i*pi/10), y+r*sin(i*pi/10), .899) for i in range(20)]))
        f.cyl((x, y, .891), r-.001, .015, "anodised", n=20)
        f.cyl((x, y, .896), r-.011, .006, "basalt", n=20, bevel=.001)
    machined(f.k, border(contour), holes, .883, .899, "worktop", .0017)


def basin(f):
    sink = f.at((-.421, -.056, 0))
    outer = [rounded(0, -.028, z, w, d, .057) for z, w, d in (
        (.838, 2.11, .661), (.883, 2.11, .661), (.899, 2.086, .64))]
    surface(f, outer[:2], "gunmetal", caps=False, smooth=False)
    surface(f, outer[1:], "anodised", caps=False, smooth=False)
    utility_surface(f, outer[2], rounded(-.421, -.056, .899, .504, .367, .052))
    lip = [rounded(0, 0, z, w, d, r) for z, w, d, r in (
        (.898, .509, .372, .055), (.907, .498, .361, .051), (.907, .461, .324, .044),
        (.898, .444, .307, .04), (.755, .403, .267, .043), (.733, .37, .233, .041),
        (.727, .326, .189, .039))]
    surface(sink, lip, "steel", caps=False)
    sink.faces(lip[-1], [tuple(range(len(lip[-1])))], "steel")
    drain = sink.at((.083, .011, .727))
    drain.cyl((0, 0, .002), .041, .006, "nickel", n=18)
    drain.disc((0, 0, .0055), .031, "black")
    for i in range(4):
        drain.at((0, 0, 0), yaw=i*pi/4).mark((0, 0, .006), .067, .006, "steel")
    dispenser(f.at((-.421, 0, 0)))
    # A recessed drain tray next to the vessel, contained by a spill lip.
    f.box((-.827, -.059, .902), (.239, .358, .011), "basalt", .003, .031)
    for i in range(6):
        f.box((-.827, -.182+.05*i, .909), (.198, .019, .012), "panel", .004)
    f.box((0, .306, .919), (2.051, .029, .059), "anodised", .007)
    for x in (-.835, .361, .72):
        f.box((x, -.346, .89), (.246, .038, .034), "rubber", .005, .012)


def storage_cell(f):
    """Removable supply cassette with a captive bail and two end detents."""
    f.box((0, 0, -.017), (.334, .329, .046), "basalt", .007, .038)
    f.box((0, 0, .015), (.317, .311, .047), "enamel", .007, .037)
    f.box((0, 0, .041), (.266, .248, .022), "gunmetal", .005, .029)
    f.box((0, .011, .054), (.204, .117, .012), "black", .003, .021)
    f.cyl((0, .021, .081), .015, .217, "anodised", X, n=10)
    f.cyl((0, .021, .081), .018, .131, "rubber", X, n=10)
    for s in BOTH:
        f.box((s*.114, .021, .063), (.037, .082, .052), "panel", .005, .009)
        f.cyl((s*.114, .021, .093), .012, .024, "brass", n=8)
        f.screw(s*.108, -.087, .052, .009)


def air_bank(f):
    """Reuse the two air scrubbers in the protected bay under the dry end."""
    f.box((0, .164, .449), (.755, .265, .703), "basalt", .009)
    f.box((0, -.124, .149), (.747, .393, .097), "gunmetal", .009, .032)
    for s in BOTH:
        p = f.at((s*.17, -.114, .155))
        p.spin((0, 0, 0), [(.02, .108), (.053, .139), (.442, .139),
                           (.474, .114), (.508, .061)], "ivory", n=16)
        p.cyl((0, 0, .526), .054, .058, "brass", n=10)
        p.pipe([(0, 0, .543), (0, 0, .594), (0, .025, .62),
                (0, .157, .62)], .021, "agedCopper")
        for z in (.138, .401):
            p.cyl((0, 0, z), .143, .038, "anodised", n=16)
        p.cyl((0, 0, .234), .141, .087, "supply", n=16)
    panel = f.at((0, -.302, .467), pitch=pi/2)
    panel.box((0, .257, 0), (.736, .208, .075), "gunmetal", .009, .017)
    panel.box((0, -.28, 0), (.736, .142, .075), "gunmetal", .009, .017)
    for s in BOTH:
        panel.box((.341*s, -.008, -.004), (.06, .482, .078), "anodised", .008)
        panel.cyl((0, -.026+.101*s, .036), .013, .674, "steel", X, n=10)
    meter(panel.at((.237, .261, .038)), .075, 1.83)
    panel.label("AIR", (.072, .258, .039), .059)
    for i in range(6):
        panel.mark((-.163, .203+.022*i, .039), .248, .012, "black")
    for i in range(3):
        panel.mark((0, -.311+.031*i, .039), .562, .016, "basalt")


def pedestal(f):
    f.box((0, 0, .049), (2.089, .654, .098), "gunmetal", .011, .065)
    f.box((0, 0, .104), (2.017, .623, .059), "rubber", .009, .049)
    f.box((-.419, .003, .371), (1.177, .609, .527), "basalt", .009, .027)
    for x in (-1.011, -.628, .195, 1.011):
        f.box((x, 0, .471), (.052, .655, .763), "gunmetal", .01)
        f.box((x, -.327, .466), (.027, .012, .692), "anodised", .003)
    for z in (.298, .646):
        storage_cell(f.at((-.821, -.312, z), pitch=pi/2))
    door = f.at((-.218, -.313, .474), pitch=pi/2)
    door.box((0, 0, 0), (.757, .704, .037), "gunmetal", .009, .034)
    door.box((0, 0, .018), (.708, .641, .021), "panel", .007, .078)
    door.box((0, 0, .031), (.641, .578, .023), "enamel", .005, .067)
    for s in BOTH:
        door.cyl((-.364, .212*s, .031), .015, .097, "steel", n=12, axis=(0, 1, 0))
        door.screw(.289, .248*s, .043)
        door.box((-.279, .164*s, .054), (.081, .117, .037), "gunmetal", .006, .016)
        door.cyl((-.28, .164*s, .071), .021, .011, "anodised", n=8)
    door.cyl((.278, .069, .052), .041, .022, "anodised", n=12)
    door.box((.278, .069, .069), (.021, .075, .021), "brass", .004)
    for i in range(4):
        door.mark((-.117, -.247+.032*i, .044), .212, .015, "basalt")
    # This pull doubles as the towel rail.
    for x in (-.434, .087):
        f.box((x, -.378, .749), (.044, .101, .047), "anodised", .008)
    f.cyl((-.174, -.428, .749), .016, .578, "nickel", X, n=12)
    air_bank(f.at((.603, 0, 0)))
    # The pump is serviced from the open end facing the port hatch.
    end = f.at((-1.036, .002, .457), pitch=pi/2, yaw=-pi/2)
    end.box((0, 0, 0), (.519, .572, .026), "enamel", .006, .044)
    end.box((0, 0, .014), (.478, .531, .012), "gunmetal", .005, .032)
    for s in BOTH:
        for t in BOTH:
            end.screw(.202*s, .228*t, .021)
    for i in range(6):
        end.box((0, -.157+i*.032, .023), (.338, .017, .012), "basalt", .004)
    end.box((0, .149, .019), (.202, .042, .016), "anodised", .004)
    end.label("H2O", (0, .149, .028), .039)


def cheek(f, sign):
    """Splayed impact jambs tie the supply rail to the counter shoulders."""
    section = [(-.294, .86), (.332, .86), (.332, 1.899), (-.186, 1.899),
               (-.226, 1.819), (-.226, 1.703), (-.043, 1.491),
               (-.043, 1.224), (-.294, 1.039)]
    rows = [[(sign*.995+dx,y,z) for y,z in section] for dx in (-.043,.043)]
    surface(f, rows, "gunmetal", smooth=False, bevel=.009)
    for y, z in ((-.178,.962), (.223,1.392), (-.116,1.806)):
        f.cyl((sign*1.043, y, z), .029, .028, "basalt", X, n=12)
        f.cyl((sign*1.059, y, z), .017, .011, "brass", X, n=6)
    f.box((sign*.999,-.297,.946), (.091,.034,.145), "anodised", .007, .014)
    f.box((sign*.999,-.23,1.764), (.091,.031,.113), "panel", .006, .014)
    f.pipe([(sign*1.013,-.228,1.01), (sign*1.013,-.085,1.178),
            (sign*1.013,-.069,1.229), (sign*1.013,-.069,1.48),
            (sign*1.013,-.086,1.525), (sign*1.013,-.199,1.713)],
           .025, "anodised", n=10)


def upper_storage(f):
    """Two dogged canister doors and an illuminated water-level indicator."""
    f.box((0, .071, 1.795), (2.065,.512,.258), "gunmetal", .013, .057)
    for x in (-.619, .503):
        f.box((x,.067,1.922), (.656,.334,.027), "enamel", .006, .041)
        for s in BOTH:
            f.box((x+s*.276,.067,1.938), (.029,.222,.012), "basalt", .003, .009)
    rail = f.at((0, -.198, 1.793), pitch=pi/2)
    for x, w in ((-.598,.708), (.496,.916)):
        p = rail.at((x,0,0))
        p.box((0,0,0), (w,.215,.045), "basalt", .005, .025)
        p.box((0,0,.026), (w-.056,.173,.023), "enamel", .006, .021)
        p.box((0,0,.043), (.254,.071,.018), "black", .004, .008)
        p.box((0,.009,.054), (.173,.024,.022), "anodised", .003)
        for s in BOTH:
            p.cyl((s*(w/2-.081),0,.042), .034, .02, "panel", n=12)
            p.cyl((s*(w/2-.081),0,.055), .017, .012, "brass", n=6)
    monitor = rail.at((-.104,0,.006))
    monitor.box((0,0,0), (.234,.226,.055), "panel", .007, .034)
    monitor.box((0,0,.033), (.176,.147,.027), "screen", .005, .016)
    monitor.label("H2O", (0,.024,.048), .052)
    for i in range(5):
        monitor.mark((-.055+i*.028,-.031,.048), .02,.024, "phosphor" if i<4 else "basalt")


def upper_frame(f):
    f.box((0, .315, 1.341), (2.056, .073, 1.093), "basalt", .011, .021)
    for x, w in ((-.457, 1.052), (.541, .913)):
        face = f.at((x, .278, 1.357), pitch=pi/2)
        face.box((0, 0, 0), (w, .885, .028), "enamel", .006, .035)
        for s in BOTH:
            for t in BOTH:
                face.screw(s*(w*.5-.048), t*.389, .015)
    f.box((.061, .266, 1.375), (.069, .152, 1.017), "gunmetal", .008, .014)
    upper_storage(f)
    for s in BOTH:
        cheek(f, s)
    # The pressure regulator and hard line terminate under the bench and in the header.
    f.pipe([(-.911, .196, .891), (-.911, .196, 1.667), (-.895, .196, 1.733),
            (-.836, .196, 1.774), (-.27, .196, 1.774), (-.232, .196, 1.835)], .016, "agedCopper")
    for z in (1.091, 1.578):
        f.box((-.911, .231, z), (.067, .091, .035), "steel", .006)
    f.box((-.894, .241, 1.326), (.142, .056, .273), "anodised", .008, .019)
    meter(f.at((-.89, .192, 1.39), pitch=pi/2), .055, 1.47)
    f.cyl((-.911, .196, 1.297), .038, .13, "anodised", n=12)
    f.at((-.911, .152, 1.297), pitch=pi/2).cyl((0, 0, 0), .032, .062, "brass", n=10)
    f.box((-.911, .115, 1.297), (.114, .028, .036), "brass", .005)
    shade = f.at((-.424, .007, 1.67))
    shade.box((0, .096, .026), (.909, .309, .083), "anodised", .011, .044)
    shade.box((0, 0, -.012), (.793, .082, .048), "basalt", .007)
    shade.cyl((0, -.017, -.038), .018, .731, "filament", X, n=12)
    for s in BOTH:
        shade.box((.41*s, .19, .09), (.056, .131, .179), "gunmetal", .008)
        shade.cyl((.365*s, -.017, -.038), .023, .039, "steel", X, n=10)
    f.k.light(shade.point((0, -.016, -.105)), "FFBA77", 5.2, radius=.217)
    shelf = f.at((.533, .135, 1.361))
    shelf.box((0, 0, 0), (.863, .311, .046), "anodised", .009, .034)
    shelf.box((0, -.012, .024), (.782, .249, .009), "rubber", .003)
    for s in BOTH:
        shelf.box((.394*s, -.004, .073), (.042, .308, .181), "gunmetal", .007)
        shelf.pipe([(.385*s, .121, -.13), (.385*s, -.094, -.025)], .012, "brass")
    shelf.cyl((0, -.138, .119), .011, .783, "nickel", X, n=10)


def towel(f):
    # A single strip travels up the shorter back flap, over the rail and down.
    # Keep the warp continuous through the two ochre woven stripes.
    path = [(.028, -.272), (.031, -.204), (.027, -.106), (.02, -.041)]
    path.extend((.017*cos(i*pi/8), .017*sin(i*pi/8)) for i in range(9))
    path.extend([(-.021, -.034), (-.023, -.098), (-.027, -.177), (-.031, -.256),
                 (-.029, -.289), (-.029, -.311), (-.028, -.327), (-.028, -.336),
                 (-.026, -.382), (-.023, -.394)])
    n = 23
    rows = []
    for y, z in path:
        row = []
        d = max(0, -z)
        for i in range(n):
            u = i/(n-1)-.5
            fold = .037*sin(16*u+d) + .014*cos(23*u-2*d)
            row.append((.294*u+.018*d, y+d*fold, z+d*(.055*u+.013*cos(14*u))))
        rows.append(row)
    for start, end, mat in ((0, 17, "linen"), (17, 18, "tie"), (18, 19, "linen"),
                            (19, 20, "tie"), (20, 22, "linen")):
        patch = [p for row in rows[start:end+1] for p in row]
        faces = [(k, k+n, k+n+1, k+1) for k in range(len(patch)-n) if (k+1) % n]
        f.faces(patch, faces, mat, smooth=True)
    for row in (rows[0], rows[-1]):
        f.pipe(row, .003, "linen", n=5)
    for i in (0, -1):
        f.pipe([row[i] for row in rows[13:]], .0026, "linen", n=5)


def flask(f):
    f.spin((0, 0, 0), [(0, 0), (0, .057), (.013, .068), (.215, .068),
                       (.228, .063), (.245, .045), (.256, .045)], "supply", n=20)
    for z in (.021, .207):
        f.cyl((0, 0, z), .07, .018, "nickel", n=18)
    f.cyl((0, 0, .254), .052, .023, "rubber")
    f.spin((0, 0, 0), [(.261, .059), (.313, .059), (.319, .053),
                       (.319, .041), (.314, .035), (.314, 0)], "steel", n=18)
    f.cyl((0, 0, .266), .062, .009, "brass")
    f.pipe([(.062, 0, .189), (.106, 0, .189), (.122, 0, .172), (.122, 0, .06),
            (.103, 0, .045), (.063, 0, .045)], .009, "steel")
    f.cyl((.122, 0, .115), .014, .112, "webbing", n=10)


def stores(f):
    tin = f.at((-.145, 0, 0))
    tin.cyl((0, 0, .103), .089, .206, "anodised", n=18)
    tin.cyl((0, 0, .099), .09, .103, "supply", n=18)
    for z in (.007, .197):
        tin.cyl((0, 0, z), .093, .014, "nickel", n=18)
    tin.cyl((0, 0, .209), .08, .012, "brass", n=16)
    tin.box((0, 0, .223), (.097, .028, .023), "anodised", .004)
    tin.box((0, -.09, .166), (.043, .019, .075), "steel", .004)
    tin.box((0, -.102, .168), (.034, .014, .044), "brass", .003)
    # Heat-sealed refill pouch. The sides draw together above the contents.
    packet = f.at((.123, -.005, 0), yaw=-.069)
    rows = [rounded(x, y, z, w, d, r, 2) for x, y, z, w, d, r in (
        (0, 0, 0, .198, .117, .027), (0, 0, .044, .207, .148, .034),
        (.004, 0, .186, .201, .139, .03), (.002, .011, .227, .212, .071, .025),
        (0, .022, .254, .232, .008, .003))]
    surface(packet, rows, "tie")
    packet.box((0, .022, .264), (.237, .016, .032), "webbing", .003)
    packet.box((.004, -.071, .155), (.121, .009, .061), "linen", .003)
    for i in range(3):
        packet.box((-.032, -.077, .141+.015*i), (.028, .004, .006), "webbing")


def build(k):
    k.finish("supply", "736650", metal=.67, rough=.43)
    k.finish("worktop", "676866", metal=.62, rough=.45)
    k.finish("filament", "FFCB82", metal=.03, rough=.28, glow=4.65)
    f = Part(k).at((-1.718, 2.434, 0), yaw=pi/2)
    k.group("Service")
    pedestal(f)
    basin(f)
    upper_frame(f)
    rest = f.at((.383, -.072, .899), yaw=-.29)
    rest.cyl((0, 0, .003), .093, .008, "rubber", n=20)
    rest.ring((0, 0, .011), .08, .006, "brass", n=20)
    k.group("RawSupplies")
    towel(f.at((-.099, -.428, .749)))
    flask(rest.at((0, 0, .007)))
    stores(f.at((.533, .13, 1.39)))
