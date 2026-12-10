import { workingTurns } from './hub-turns';
import { dockedRoom, peopleLayout, PH, rowCenters, wirePeople, type DockRoom, type PeopleLayout, type PersonChip, type PersonRoute } from './map-people';
import { joinRoads, roadForks, type Way } from './map-roads';
import { departmentPeople, wholeCompanyPeople } from './org';
import type { Org } from './types';
import { along, orthoRoute, orthoThrough, type Rect } from './ui/ortho';
import type { Point } from './ui/wires';

/* World coordinates: people on top, the orchestrator in the middle, departments in two columns around him. A chip of the
   whole-company row is CHIP_W wide and at least CHIP_H tall: every chip of the row is as tall as the one whose words need
   the most, as the map measures them. */
export const W = 1200, H = 900, CX = W / 2, CY = 420, HUB = 120;
const CHIP_W = 160, CHIP_H = 56, CHIP_GAP = 20;
/* A card grows by its turn strip while any department works in the turn, to what the card of the most words needs and to the
   stack of people docked beside one card, so every card of the map stays the same size and each docked chip's line runs
   straight into the side of its card. */
export const DEPT_W = 280, DEPT_H = 160;
const DEPT_H_TURN = 196;
/* Up to two rows sit at the four corners, further out when the cards grow taller; more rows stack evenly around the hub, this
   far apart. Cards never come closer than ROW_GAP, and a person between two cards of a column keeps clear of the people
   docked beside them. */
const CORNER = 220, ROW = 220, ROW_GAP = 32;
/* The tallest row that stands over the hub's corner: a single row taller than this starts where
   such a row starts and grows down past the hub, so the hub stays beside its top. */
const TALL = 2 * CORNER - ROW_GAP;
/* Room between the people and the top row, and above whatever comes below the hub or the lowest row. */
export const GAP = 28;
/* Where a department trace turns: 84 out from the hub's middle, under the hub, and the inner side of each column. */
const BEND = 84, INNER = 210;
/* The glow around the hub, and the hint of an empty map under it. */
export const HALO = 260, START_H = 120;

export type DeptSpot = { x: number; y: number; w: number; h: number; path: Point[] };
const NO_ROOM: DockRoom = { stack: 0, gutter: 0 };

/* How far above or below the hub each row's middle sits, a row as tall as its tallest block. Up to two rows sit at the corners,
   further out when they grow taller, but a single row taller than TALL grows down; more rows stack around the hub, at least
   ROW apart. */
function rowOffsets(heights: readonly number[], room = NO_ROOM): number[] {
  const apart = (a: number, b: number) => Math.max((a + b) / 2 + ROW_GAP, room.stack + room.gutter);
  if (heights.length === 1 && heights[0]! > TALL) return [heights[0]! / 2 - CORNER - TALL / 2];
  if (heights.length <= 2) {
    const corner = Math.max(CORNER, apart(heights[0] ?? 0, heights.at(-1) ?? 0) / 2);
    return [-corner, corner].slice(0, heights.length);
  }
  const mids = [0];
  for (let r = 1; r < heights.length; r++) mids.push(mids[r - 1]! + Math.max(ROW, apart(heights[r - 1]!, heights[r]!)));
  return mids.map(m => m - (mids[0]! + mids.at(-1)!) / 2);
}

/* How tall the cards of the map are: taller for the turn strip while any department works in the turn, and as tall as the
   words of one need, as measured on the screen. */
const cardHeight = (org: Org, need: number): number => Math.max(workingTurns(org.departments).length ? DEPT_H_TURN : DEPT_H, need);

/* A card in the columns. entry: how far down it the way from
   the hub comes in; the middle when none. */
export type ColumnBlock = { w: number; h: number; entry?: number };

/* Blocks fill the left and right columns in turn, top row first, the two of a row level at the top of the row. A way from
   the hub level with the hub runs straight out; the others run out under the hub, turn up or down beside it and come into
   the near side of their block, all at right angles. */
export function blockLayout(blocks: readonly ColumnBlock[], room = NO_ROOM): DeptSpot[] {
  const rows = Array.from({ length: Math.ceil(blocks.length / 2) }, (_, r) => Math.max(...blocks.slice(2 * r, 2 * r + 2).map(b => b.h)));
  const offsets = rowOffsets(rows, room);
  return blocks.map((b, i) => {
    const side = i % 2 ? 1 : -1, row = Math.floor(i / 2);
    const y = CY + offsets[row]! - rows[row]! / 2;
    const edgeX = CX + side * INNER;
    const at = y + (b.entry ?? b.h / 2);
    return {
      x: side < 0 ? edgeX - b.w : edgeX,
      y,
      w: b.w,
      h: b.h,
      path: at !== CY ? [[CX, CY], [CX + side * BEND, CY], [CX + side * BEND, at], [edgeX, at]] : [[CX, CY], [edgeX, CY]],
    };
  });
}

/* Departments of the map, each a card. */
export const deptLayout = (n: number, h = DEPT_H, room = NO_ROOM): DeptSpot[] => blockLayout(Array.from({ length: n }, () => ({ w: DEPT_W, h })), room);

/* The people sit just above the top row, ch tall, and their bus runs 14 below them. */
const chipsTop = (spots: readonly Rect[], h: number, ch: number): number => Math.min(CY - CORNER - h / 2, ...spots.map(s => s.y)) - GAP - ch;
const chipCenters = (n: number) => rowCenters(n, CHIP_W, CHIP_GAP);

/* A block of the map, as a person's arrangement names it. */
export const HUB_KEY = 'hub';
export const deptKey = (id: string) => `dept:${id}`;
export const personKey = (id: string) => `person:${id}`;
/* Where a person put blocks: the top left of each, by its key. A block not in it stands where the map places it. */
export type Placed = Record<string, { x: number; y: number }>;
/* A line of the map a person may bend, as their arrangement names it: the trace to a department by its block's key, the line
   to a person moved out of the people's row by theirs, the way from the people's row down to the hub, and a department
   person's line to one of their departments. */
export const PEOPLE_LINE = 'people';
export const routeKey = (personId: string, deptId: string) => `${personKey(personId)}:${deptKey(deptId)}`;
/* The bends a person put on lines, each line's in order from where it starts. A line runs through its bends at right angles
   wherever its blocks stand; a line not in it runs its own way. */
export type Bends = Record<string, Point[]>;
/* A line a person may bend: its name, its points as drawn, and the blocks it joins, the people's row named as its line. */
export type MapLine = { key: string; pts: Point[]; ends: [string, string] };
/* How tall the chip of the most words needs to be, as measured on the screen: in the whole-company row and among the
   department people. A chip is never shorter than it was before its words wrapped. */
export type ChipNeed = { top?: number; dept?: number };

export type Block = { key: string; rect: Rect };
/* via: the dot where the trace turns towards its card, on the trace the map draws itself. */
type ArrangedDept = DeptSpot & { id: string; via: Point | null };
/* A whole-company person's card and the way to it from the hub. apart: the person took the card out of the row, and it has a
   line of its own from the middle of the hub. */
export type TopPerson = Rect & { id: string; path: Point[]; apart: boolean };
/* The quiet lines of the people who stay in the row: a line down from each card, the bus, the way from it to the hub, and the
   dot where that way leaves the bus. */
type Bus = { lines: Point[][]; drop: Point[]; via: Point };

export type MapArrangement = {
  hub: Rect;
  depts: ArrangedDept[];
  divisionOf: ReadonlyMap<string, string>;
  top: TopPerson[];
  bus: Bus | null;
  people: PeopleLayout;
  /* Every block, for the grips that move them and for what Fit shows. */
  blocks: Block[];
  /* Where the roads fork, for a dot like the one where a trace turns. */
  forks: Point[];
  /* The lines a person may bend, the traces of departments last. */
  lines: MapLine[];
};

const pointAt = ([x, y]: Point): Rect => ({ x, y, w: 0, h: 0 });
const samePlace = (a: Rect, b: Rect) => a.x === b.x && a.y === b.y;
const samePts = (a: Point[], b: Point[]) => a.length === b.length && a.every((p, i) => p[0] === b[i]![0] && p[1] === b[i]![1]);
const shifted = (pts: Point[], dx: number, dy: number): Point[] => pts.map(([x, y]) => [x + dx, y + dy]);
const placedAt = <R extends Rect>(placed: Placed, key: string, rect: R): R => (placed[key] ? { ...rect, x: placed[key].x, y: placed[key].y } : rect);

/* Drops repeated points and points in the middle of a straight run. */
function tidy(pts: Point[]): Point[] {
  const out: Point[] = [];
  for (const p of pts) {
    const last = out[out.length - 1], before = out[out.length - 2];
    if (last && last[0] === p[0] && last[1] === p[1]) continue;
    if (last && before && ((before[0] === last[0] && last[0] === p[0]) || (before[1] === last[1] && last[1] === p[1]))) out[out.length - 1] = p;
    else out.push(p);
  }
  return out;
}

/* Whether a line runs through the inside of any of these blocks. */
function crossesAny(pts: Point[], rects: Rect[]): boolean {
  return pts.slice(1).some((b, i) => {
    const a = pts[i]!;
    return rects.some(r => Math.max(a[0], b[0]) > r.x && Math.min(a[0], b[0]) < r.x + r.w && Math.max(a[1], b[1]) > r.y && Math.min(a[1], b[1]) < r.y + r.h);
  });
}

type Placing = { key: string; home: Rect; rect: Rect };
/* A line that may be bent: its name, where it starts and ends, the blocks it joins, whether it runs as the map lays it out,
   and whether it leaves the hub along its middle line. */
type Bendable = { key: string; from: Rect; to: Rect; ends: string[]; home: boolean; across?: boolean };

/* A division takes the place of its first department. Empty divisions follow the other cards. */
function overviewIds(org: Org, divisionOf: ReadonlyMap<string, string>): string[] {
  return [...new Set([
    ...org.departments.map(d => divisionOf.get(d.id) ?? d.id),
    ...(org.divisions ?? []).map(v => v.id),
  ])];
}

/* A person who works only within a division belongs on its map, unless they run the division itself. */
function overviewPeople(org: Org, divisionOf: ReadonlyMap<string, string>) {
  const owners = new Map((org.divisions ?? []).map(d => [d.id, d.ownerPersonId]));
  return departmentPeople(org).map(p => {
    const outside = p.departments.some(id => !divisionOf.has(id));
    const places = p.departments.flatMap(id => {
      const division = divisionOf.get(id);
      return !division || outside || owners.get(division) === p.id ? [division ?? id] : [];
    });
    return { id: p.id, departments: [...new Set(places)] };
  }).filter(p => p.departments.length > 0);
}

/* What a line between blocks knows of the map: every block where the person put it, the bends they put on lines, and the hub. */
type Scene = { all: Placing[]; bends: Bends; middle: Point; hubMoved: boolean };
const others = (s: Scene, ...ends: string[]) => s.all.filter(b => !ends.includes(b.key)).map(b => b.rect);
const movedOthers = (s: Scene, ...ends: string[]) => s.all.filter(b => !ends.includes(b.key) && !samePlace(b.rect, b.home)).map(b => b.rect);
/* A line through its bends, from the way it runs without them; null for a line the person did not bend. */
function bent(s: Scene, line: Bendable | null, pts: Point[]): Point[] | null {
  const at = line ? s.bends[line.key] : undefined;
  return line && at?.length ? orthoThrough(line.from, at, line.to, others(s, ...line.ends), { pts, home: line.home, across: line.across }) : null;
}

type PlacedBlock = Placing & { id: string; path: Point[] };

/* A block's trace stays in place unless a block has moved across it or one of its ends has moved. */
function hubTrace(s: Scene, b: PlacedBlock): Way {
  const kept = !s.hubMoved && samePlace(b.rect, b.home) && !crossesAny(b.path, movedOthers(s, HUB_KEY, b.key));
  return { pts: kept ? b.path : orthoRoute(pointAt(s.middle), b.rect, others(s, HUB_KEY, b.key)), fixed: kept, ends: [null, b.rect] };
}

/* The whole-company people's chips over the top row, where the person put each. */
function topRow(org: Org, placed: Placed, spots: readonly Rect[], h: number, ch: number): { tops: (Placing & { id: string })[]; top: number; bus: number } {
  const people = wholeCompanyPeople(org);
  const top = chipsTop(spots, h, ch), centers = chipCenters(people.length);
  const tops = people.map((p, i) => {
    const home = { x: centers[i]! - CHIP_W / 2, y: top, w: CHIP_W, h: ch };
    return { id: p.id, key: personKey(p.id), home, rect: placedAt(placed, personKey(p.id), home) };
  });
  return { tops, top, bus: top + ch + 14 };
}

/* The way down from the people's row to the hub: straight down above the hub, or around a block moved into its way, and
   through the bends the person put on it. */
function busDrop(s: Scene, join: Point): Point[] {
  const straight: Point[] = [join, [CX, CY - HUB]];
  const own = s.hubMoved || crossesAny(straight, movedOthers(s, HUB_KEY)) ? orthoRoute(pointAt(join), pointAt(s.middle), others(s, HUB_KEY)) : straight;
  return bent(s, { key: PEOPLE_LINE, from: pointAt(join), to: pointAt(s.middle), ends: [HUB_KEY], home: own === straight }, own) ?? own;
}

/* The bus under the row: across from the outermost chip to the other, and a line down to it from each chip between them. */
function busLines(xs: readonly number[], join: Point, under: (x: number) => Point): Point[][] {
  const lo = Math.min(...xs, join[0]), hi = Math.max(...xs, join[0]), bus = join[1];
  const across = tidy([...(xs.includes(lo) ? [under(lo)] : []), [lo, bus], [hi, bus], ...(xs.includes(hi) && hi !== lo ? [under(hi)] : [])]);
  return [across, ...xs.filter(x => x !== lo && x !== hi).map((x): Point[] => [under(x), [x, bus]])];
}

/* The people who stay in the row keep its bus; the way down from it starts above the hub, or as near above it as the row
   reaches. */
function peopleBus(s: Scene, tops: readonly Placing[], top: number, bus: number, ch: number): Bus | null {
  const xs = tops.filter(t => samePlace(t.rect, t.home)).map(t => t.rect.x + CHIP_W / 2);
  if (!xs.length) return null;
  const join: Point = [s.hubMoved ? Math.min(Math.max(s.middle[0], Math.min(...xs)), Math.max(...xs)) : CX, bus];
  return { lines: busLines(xs, join, x => [x, top + ch]), drop: busDrop(s, join), via: join };
}

/* A whole-company person's way: down the bus from the hub, or a line of its own from the hub's middle once moved out. */
function topWay(s: Scene, t: Placing, row: { bus: Bus | null; top: number; busY: number }): { apart: boolean; way: Way } {
  const apart = !samePlace(t.rect, t.home), x = t.rect.x + CHIP_W / 2;
  if (apart) return { apart, way: { pts: orthoRoute(pointAt(s.middle), t.rect, others(s, HUB_KEY, t.key)), ends: [null, t.rect] } };
  return { apart, way: { pts: tidy([...[...(row.bus?.drop ?? [])].reverse(), [x, row.busY], [x, row.top]]), fixed: true } };
}

/* The department people docked at the cards: a person docked beside one department goes where it goes. */
function dockedChips(base: PeopleLayout, placed: Placed, cardById: ReadonlyMap<string, Placing>): (Placing & { id: string; home: PersonChip; rect: PersonChip })[] {
  return base.chips.map(c => {
    const own = base.routes.filter(r => r.personId === c.id);
    const dock = own.length === 1 && own[0]!.pts.length === 2 ? cardById.get(own[0]!.deptId) : undefined;
    const beside = dock ? { ...c, x: c.x + dock.rect.x - dock.home.x, y: c.y + dock.rect.y - dock.home.y } : c;
    return { id: c.id, key: personKey(c.id), home: c, rect: placedAt(placed, personKey(c.id), beside) };
  });
}

/* What arrangeMap puts together: where everything stands and the ways between, before the ways join into roads. */
type Laid = {
  scene: Scene;
  hub: Rect;
  blocks: PlacedBlock[];
  divisionOf: ReadonlyMap<string, string>;
  tops: (Placing & { id: string })[];
  bus: Bus | null;
  traces: Way[];
  topWays: { t: Placing & { id: string }; apart: boolean; way: Way }[];
  shown: PeopleLayout;
  routesHome: boolean[];
  cardById: Map<string, Placing>;
  chipById: Map<string, Placing>;
};

/* The ways in the order they join into roads, and what a person may bend of each. */
function waysOf(l: Laid): { ways: Way[]; bendable: (Bendable | null)[]; busWays: Way[] } {
  const { scene, blocks, cardById, chipById } = l;
  const middle = pointAt(scene.middle);
  const busWays: Way[] = l.bus ? [...l.bus.lines, l.bus.drop].map(pts => ({ pts, fixed: true })) : [];
  const routeWays: Way[] = l.shown.routes.map(r => ({ pts: r.pts, ends: [cardById.get(r.deptId)!.rect, chipById.get(r.personId)!.rect] }));
  const bendable: (Bendable | null)[] = [
    ...blocks.map((b, i) => ({ key: b.key, from: middle, to: b.rect, ends: [HUB_KEY, b.key], home: !!l.traces[i]!.fixed, across: true })),
    ...l.topWays.map(({ t, apart }) => (apart ? { key: t.key, from: middle, to: t.rect, ends: [HUB_KEY, t.key], home: false } : null)),
    ...busWays.map(() => null),
    ...l.shown.routes.map((r, i) => {
      const dept = cardById.get(r.deptId)!, chip = chipById.get(r.personId)!;
      return { key: routeKey(r.personId, r.deptId), from: dept.rect, to: chip.rect, ends: [chip.key, dept.key], home: l.routesHome[i]! };
    }),
  ];
  return { ways: [...l.traces, ...l.topWays.map(w => w.way), ...busWays, ...routeWays], bendable, busWays };
}

/* Lines that run side by side join into roads: the traces from the hub and the people's row keep their place where the map
   places them, and the lines of people and of what was moved come onto them or onto each other. The bent lines keep their
   place, and the others join the roads again around them; a line that runs as it was drawn through all its bends leaves the
   roads as they are. */
function roadsOf(scene: Scene, ways: Way[], bendable: (Bendable | null)[]): Point[][] {
  const blocks = scene.all.map(b => b.rect);
  const roads = joinRoads(ways, blocks);
  const through = bendable.map((line, i) => bent(scene, line, roads[i]!));
  if (!through.some((pts, i) => pts && !samePts(pts, roads[i]!))) return roads;
  return joinRoads(
    ways.map((w, i) => {
      const pts = through[i];
      return pts ? { pts: samePts(pts, roads[i]!) ? roads[i]! : pts, fixed: true } : w;
    }),
    blocks,
  );
}

/* Where every block of the map stands for this person, and the ways between them, before they join into roads. */
function layOut(org: Org, placed: Placed, bends: Bends, need: number, chipNeed: ChipNeed): Laid {
  const ch = Math.max(CHIP_H, Math.ceil(chipNeed.top ?? 0)), ph = Math.max(PH, Math.ceil(chipNeed.dept ?? 0));
  const divisionOf = new Map((org.divisions ?? []).flatMap(v => v.departmentIds.map(id => [id, v.id] as const)));
  const ids = overviewIds(org, divisionOf);
  const people = overviewPeople(org, divisionOf);
  const words = cardHeight(org, need);
  const spots = (h: number, room?: DockRoom) => deptLayout(ids.length, h, room).map((spot, i) => ({ ...spot, id: ids[i]! }));
  const room = dockedRoom(spots(words), people, ph);
  const h = Math.max(words, room.stack);
  const homes = spots(h, room);
  const hubHome = { x: CX - HUB, y: CY - HUB, w: 2 * HUB, h: 2 * HUB };
  const hub = placedAt(placed, HUB_KEY, hubHome);
  const blocks = homes.map(({ id, path, ...home }) => ({ id, path, home, key: deptKey(id), rect: placedAt(placed, deptKey(id), home) }));
  const { tops, top, bus: busAt } = topRow(org, placed, homes, h, ch);
  const base = peopleLayout(homes, people, ph);
  const cardById = new Map<string, Placing>(blocks.map(b => [b.id, b]));
  const chips = dockedChips(base, placed, cardById);
  const chipById = new Map<string, Placing>(chips.map(c => [c.id, c]));
  const scene: Scene = { all: [{ key: HUB_KEY, home: hubHome, rect: hub }, ...blocks, ...tops, ...chips], bends, middle: [hub.x + HUB, hub.y + HUB], hubMoved: !samePlace(hub, hubHome) };
  const bus = peopleBus(scene, tops, top, busAt, ch);
  const moved = Object.keys(placed).length ? movedPeople(base, chips, chipById, cardById, (...e) => others(scene, ...e), (...e) => movedOthers(scene, ...e)) : { people: base, home: base.routes.map(() => true) };
  return {
    scene, hub, blocks, divisionOf, tops, bus, cardById, chipById,
    traces: blocks.map(b => hubTrace(scene, b)),
    topWays: tops.map(t => ({ t, ...topWay(scene, t, { bus, top: top + ch, busY: busAt }) })),
    shown: moved.people,
    routesHome: moved.home,
  };
}

/* Where every block of the map stands for this person, and the lines between them. Nothing moved, it is the map as the map
   places it. A moved block keeps its lines at right angles: a line whose ends stand as placed keeps its way unless a moved
   block now stands across it; any other is routed again, around the blocks in its way. A person docked beside a department
   goes with it. A line the person bent runs through its bends,
   and the others join it where they run beside it. need: how tall the card of the most words needs to be; chipNeed: how
   tall the chips of the most words need to be. Every chip of a row takes that height, in whole pixels; the cards grow to
   the chips docked beside one, and the rows move apart for a chip between two cards of a column. */
export function arrangeMap(org: Org, placed: Placed = {}, bends: Bends = {}, need = 0, chipNeed: ChipNeed = {}): MapArrangement {
  const l = layOut(org, placed, bends, need, chipNeed);
  const { ways, bendable, busWays } = waysOf(l);
  const roads = roadsOf(l.scene, ways, bendable);
  const traceRoads = roads.splice(0, l.traces.length), topRoads = roads.splice(0, l.topWays.length);
  const routeRoads = roads.slice(busWays.length);
  const arranged = l.blocks.map((b, i) => {
    const path = traceRoads[i]!;
    return { id: b.id, ...b.rect, path, via: l.traces[i]!.fixed && samePts(path, b.path) && path.length > 2 ? path[2]! : null };
  });
  const arrangedTop: TopPerson[] = l.topWays.map(({ t, apart }, i) => ({ id: t.id, ...t.rect, path: topRoads[i]!, apart }));
  const people = roadsForPeople(l.shown, routeRoads);
  const drawn = [...traceRoads, ...l.topWays.flatMap((w, i) => (w.apart ? [topRoads[i]!] : [])), ...busWays.map(w => w.pts), ...people.routes.map(r => r.pts)];
  return {
    hub: l.hub,
    depts: arranged,
    divisionOf: l.divisionOf,
    top: arrangedTop,
    bus: l.bus,
    people,
    blocks: l.scene.all.map(({ key, rect }) => ({ key, rect })),
    forks: roadForks(drawn, l.scene.all.map(b => b.rect)),
    lines: [
      ...l.shown.routes.map((r, i): MapLine => ({ key: routeKey(r.personId, r.deptId), pts: routeRoads[i]!, ends: [deptKey(r.deptId), personKey(r.personId)] })),
      ...(l.bus ? [{ key: PEOPLE_LINE, pts: l.bus.drop, ends: [HUB_KEY, PEOPLE_LINE] } satisfies MapLine] : []),
      ...arrangedTop.filter(t => t.apart).map((t): MapLine => ({ key: personKey(t.id), pts: t.path, ends: [HUB_KEY, personKey(t.id)] })),
      ...arranged.map((d): MapLine => ({ key: deptKey(d.id), pts: d.path, ends: [HUB_KEY, deptKey(d.id)] })),
    ],
  };
}

function roadsForPeople(people: PeopleLayout, roads: Point[][]): PeopleLayout {
  if (roads.every((pts, i) => pts === people.routes[i]!.pts)) return people;
  const routes = people.routes.map((r, i) => ({ ...r, pts: roads[i]! }));
  return { chips: people.chips, routes, ...wirePeople(routes, people.chips) };
}

export const cardsOf = (arr: MapArrangement): Map<string, Rect> => new Map(arr.depts.map(d => [d.id, d]));

export const overviewId = (arr: MapArrangement, deptId: string): string => arr.divisionOf.get(deptId) ?? deptId;

/* Messages from a nested department reach its division's card on the overview. */
export const traceTo = (arr: MapArrangement, deptId: string): Point[] | null =>
  arr.depts.find(d => d.id === overviewId(arr, deptId))?.path ?? null;

/* The bends of a line with one more where a click on it landed: on the nearest point of the line as drawn, on its corner when
   the click is within snap of one, in its place among the others along the line. */
export function bendAt(pts: Point[], bends: Point[], click: Point, snap: number): Point[] {
  const far = (p: Point) => Math.hypot(p[0] - click[0], p[1] - click[1]);
  let at: Point = pts[0]!;
  pts.slice(1).forEach((b, i) => {
    const a = pts[i]!, k = a[1] === b[1] ? 0 : 1;
    const lo = Math.min(a[k], b[k]), hi = Math.max(a[k], b[k]);
    const near: Point = k ? [a[0], Math.min(hi, Math.max(lo, Math.round(click[1])))] : [Math.min(hi, Math.max(lo, Math.round(click[0]))), a[1]];
    if (far(near) < far(at)) at = near;
  });
  const corner = pts.slice(1, -1).filter(p => far(p) <= snap).sort((p, q) => far(p) - far(q))[0];
  const point = corner ?? at;
  const where = along(pts, point);
  const after = bends.findIndex(b => along(pts, b) > where);
  return after < 0 ? [...bends, point] : [...bends.slice(0, after), point, ...bends.slice(after)];
}

/* The department people with their routes where their cards and departments now stand: a route whose two ends moved
   together moves with them, unless a moved block stands across it; any other is routed again. */
function movedPeople(
  base: PeopleLayout,
  chips: { id: string; key: string; home: PersonChip; rect: PersonChip }[],
  chipById: Map<string, { key: string; home: Rect; rect: Rect }>,
  deptById: Map<string, Placing>,
  others: (...ends: string[]) => Rect[],
  movedOthers: (...ends: string[]) => Rect[],
): { people: PeopleLayout; home: boolean[] } {
  const home: boolean[] = [];
  const routes: PersonRoute[] = base.routes.map(r => {
    const chip = chipById.get(r.personId)!, dept = deptById.get(r.deptId)!;
    const dx = chip.rect.x - chip.home.x, dy = chip.rect.y - chip.home.y;
    const pts = shifted(r.pts, dx, dy);
    const kept = dx === dept.rect.x - dept.home.x && dy === dept.rect.y - dept.home.y && !crossesAny(pts, movedOthers(chip.key, dept.key));
    home.push(kept);
    if (kept) return { ...r, pts };
    return { ...r, pts: orthoRoute(dept.rect, chip.rect, others(chip.key, dept.key)) };
  });
  const placedChips = chips.map(c => c.rect);
  return { people: { chips: placedChips, routes, ...wirePeople(routes, placedChips) }, home };
}

/* The part of the world that has something on it, so Fit fills the screen with it: the hub with its glow, the hint under it
   on an empty map, every block and every line. */
export function arrangedBounds(arr: MapArrangement, org: Org): { x0: number; y0: number; x1: number; y1: number } {
  const mx = arr.hub.x + HUB;
  const below = arr.hub.y + 2 * HUB + GAP + (org.departments.length || arr.depts.length ? 0 : START_H);
  const b = { x0: mx - HALO, x1: mx + HALO, y0: arr.hub.y, y1: below };
  const grow = (x0: number, y0: number, x1: number, y1: number) => {
    b.x0 = Math.min(b.x0, x0);
    b.y0 = Math.min(b.y0, y0);
    b.x1 = Math.max(b.x1, x1);
    b.y1 = Math.max(b.y1, y1);
  };
  for (const { rect: r } of arr.blocks) grow(r.x, r.y, r.x + r.w, r.y + r.h);
  for (const pts of [...arr.depts.map(d => d.path), ...arr.top.map(t => t.path), ...arr.people.wires.map(w => w.pts)]) for (const [x, y] of pts) grow(x, y, x, y);
  return b;
}
