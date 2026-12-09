import { departmentLinks, type DepartmentLink, type DivisionLinkKind, type DivisionPipeline } from '@hornhoof/protocol/divisions';
import type { PersonChip, PersonRoute } from './map-people';
import { CH, CW } from './screens/schema';
import { orthoRoute, type Rect } from './ui/ortho';
import type { Point } from './ui/wires';

/* A division on the company map, drawn with what the map and a department's schema draw already (#2470): a frame with the
   division's name, its project manager at the top on the side towards the hub, where the way from the hub comes in, and its
   departments as the map's cards. They stand in columns by their place in the division's pipelines, left to right, with a
   line for each hand-off and one under the row for each return; a pipeline longer than a row goes on in a band below.
   Departments in no pipeline stand in rows under it. The people who run or reach its departments stand outside the frame on
   the far side, each with a line to each of those departments. World pixels, from the block's top left. */
const PAD = 28, HEADING = 72, GAP_X = 72, GAP_Y = 48, AWAY = 48, PERSON_GAP = 12;
/* Returns run a third of a row gap under their cards, people's lines a third of it above theirs, so neither runs on the other. */
const LANE = GAP_Y / 3;
/* The project manager is an employee's chip, as a department's schema draws one, and the heading over it its frame's. */
export const MANAGER_W = CW, MANAGER_H = CH;
/* A division is as many cards wide as stand well on a screen: no fewer than three, no more than eight. */
const MIN_COLS = 3, MAX_COLS = 8, WIDE = 1.6;

export type Size = { w: number; h: number };
export type DivisionCard = Rect & { id: string };
export type DivisionLine = { from: string; to: string; kind: DivisionLinkKind; pts: Point[] };
/* A person beside a division, with the departments of it they run or reach. */
export type DivisionPersonInput = { id: string; departments: readonly string[] };
/* runs: the person runs the department, and the line is theirs as its responsible person; else they only reach it. */
export type DivisionRoute = PersonRoute & { runs: boolean };
export type DivisionInput = { departmentIds: readonly string[]; pipelines: readonly DivisionPipeline[]; manager: boolean };
export type DivisionPlacing = {
  card: Size;
  chip: Size;
  /* Where the hub stands: 1 to the right of the division, -1 to the left. */
  towards: -1 | 1;
  people: readonly DivisionPersonInput[];
  /* Who runs each department, by its id. */
  owners: ReadonlyMap<string, string | null>;
};
export type DivisionLayout = {
  /* The block: the frame and the people beside it. */
  w: number;
  h: number;
  frame: Rect;
  manager: Rect | null;
  /* Where the way from the hub comes in, on the side of the frame towards it, and on from there to the manager. */
  entry: Point;
  managerWay: Point[];
  cards: DivisionCard[];
  lines: DivisionLine[];
  chips: PersonChip[];
  routes: DivisionRoute[];
};

const right = (r: Rect) => r.x + r.w, bottom = (r: Rect) => r.y + r.h;
const midX = (r: Rect) => r.x + r.w / 2, midY = (r: Rect) => r.y + r.h / 2;
const through = (a: Point, b: Point, r: Rect) =>
  Math.max(a[0], b[0]) > r.x && Math.min(a[0], b[0]) < right(r) && Math.max(a[1], b[1]) > r.y && Math.min(a[1], b[1]) < bottom(r);
const crossesAny = (pts: Point[], rects: readonly Rect[]) => pts.slice(1).some((b, i) => rects.some(r => through(pts[i]!, b, r)));

/* The hand-offs of a department that come back to one still on the way to it, walking the departments in their order. */
function closeLoops(id: string, links: readonly DepartmentLink[], state: Map<string, 'open' | 'done'>, back: Set<DepartmentLink>): void {
  state.set(id, 'open');
  for (const l of links.filter(x => x.kind === 'next' && x.from === id)) {
    if (state.get(l.to) === 'open') back.add(l);
    else if (!state.has(l.to)) closeLoops(l.to, links, state, back);
  }
  state.set(id, 'done');
}

/* Where the walk for loops starts: each pipeline's first stages, those no hand-off leads to, then its other stages in their
   order, then the division's other departments. So the hand-off that goes back is the one against the pipeline, whatever
   order the company keeps its departments in. */
function walkOrder(ids: readonly string[], pipelines: readonly DivisionPipeline[]): string[] {
  const known = new Set(ids);
  const stages = pipelines.flatMap(p => {
    const led = new Set(p.links.filter(l => l.kind === 'next').map(l => l.to));
    return [...p.stages.filter(s => !led.has(s.id)), ...p.stages];
  });
  return [...new Set([...stages.map(s => s.departmentId).filter(id => known.has(id)), ...ids])];
}

/* The lines between departments of all the division's pipelines, each pair and kind once. A hand-off back to a department
   still on the way to it from the pipeline's start (text, video, then text again) is drawn as a return. */
function flowLines(ids: readonly string[], pipelines: readonly DivisionPipeline[]): DepartmentLink[] {
  const known = new Set(ids);
  const links = pipelines.flatMap(departmentLinks).filter(l => known.has(l.from) && known.has(l.to));
  const state = new Map<string, 'open' | 'done'>(), back = new Set<DepartmentLink>();
  for (const id of walkOrder(ids, pipelines)) if (!state.has(id)) closeLoops(id, links, state, back);
  const drawn = new Map<string, DepartmentLink>();
  for (const l of links) {
    const kind: DivisionLinkKind = back.has(l) ? 'return' : l.kind;
    drawn.set(`${l.from}\n${l.to}\n${kind}`, drawn.get(`${l.from}\n${l.to}\n${kind}`) ?? { ...l, kind });
  }
  return [...drawn.values()];
}

/* Each department's column: the most hand-offs on a way to it. Only departments some line touches have one. */
function columnsOf(ids: readonly string[], lines: readonly DepartmentLink[]): Map<string, number> {
  const column = new Map(ids.filter(id => lines.some(l => l.from === id || l.to === id)).map(id => [id, 0]));
  const next = lines.filter(l => l.kind === 'next');
  for (let pass = 0, moved = true; moved && pass <= ids.length; pass++) {
    moved = false;
    for (const l of next) {
      if (column.get(l.from)! + 1 <= column.get(l.to)!) continue;
      column.set(l.to, column.get(l.from)! + 1);
      moved = true;
    }
  }
  return column;
}

/* Departments in rows of cols: those of the pipeline by column, a band of cols columns at a time, then the others. */
function grid(ids: readonly string[], column: Map<string, number>, cols: number): string[][][] {
  const byColumn: string[][] = [];
  for (const id of ids) if (column.has(id)) (byColumn[column.get(id)!] ??= []).push(id);
  const bands: string[][][] = [];
  for (let c = 0; c < byColumn.length; c += cols) bands.push(Array.from(byColumn.slice(c, c + cols), ids => ids ?? []));
  const apart = ids.filter(id => !column.has(id));
  for (let i = 0; i < apart.length; i += cols) bands.push(apart.slice(i, i + cols).map(id => [id]));
  return bands;
}

/* The cards of the bands from top down, and where the last band ends. */
function placeCards(bands: string[][][], card: Size, top: number): { cards: DivisionCard[]; end: number } {
  const cards: DivisionCard[] = [];
  let y = top;
  for (const band of bands) {
    band.forEach((ids, c) => ids.forEach((id, k) => cards.push({ id, x: PAD + c * (card.w + GAP_X), y: y + k * (card.h + GAP_Y), ...card })));
    y += Math.max(...band.map(ids => ids.length)) * (card.h + GAP_Y);
  }
  return { cards, end: y - GAP_Y };
}

/* A hand-off runs from the side of one card into the side of the next; a return runs back under the two. Where either way
   would cross another card, the line goes around. */
function lineOf(l: DepartmentLink, a: Rect, b: Rect, others: readonly Rect[]): Point[] {
  const lane = Math.max(bottom(a), bottom(b)) + LANE;
  const own: Point[] = l.kind === 'next'
    ? [[right(a), midY(a)], [b.x, midY(b)]]
    : [[midX(a), bottom(a)], [midX(a), lane], [midX(b), lane], [midX(b), bottom(b)]];
  const straight = l.kind === 'return' || (midY(a) === midY(b) && right(a) < b.x);
  return straight && !crossesAny(own, others) ? own : orthoRoute(a, b, others);
}

/* The people beside the frame on its far side, each level with the first of their departments where there is room. */
function placeChips(people: readonly DivisionPersonInput[], cards: Map<string, DivisionCard>, chip: Size, x: number): PersonChip[] {
  let free = HEADING;
  return people.map(p => {
    const first = p.departments.map(id => cards.get(id)).find(c => c !== undefined);
    const y = Math.max(free, first ? midY(first) - chip.h / 2 : free);
    free = y + chip.h + PERSON_GAP;
    return { id: p.id, x, y, ...chip };
  });
}

/* A person's line to a department, from it as the map's people's lines run: up out of the top of its card into the gap above
   its row, along that gap to the trunk between the people and the frame, along the trunk and into the side of their chip.
   Rows and the people's column keep these gaps clear, so a line runs through no card, and the lines of a row run on one
   another as roads do. */
function routeTo(chip: PersonChip, card: DivisionCard, trunk: number): Point[] {
  const side = chip.x < trunk ? right(chip) : chip.x;
  const lane = card.y - LANE;
  return [[midX(card), card.y], [midX(card), lane], [trunk, lane], [trunk, midY(chip)], [side, midY(chip)]];
}

function routesOf(placing: DivisionPlacing, chips: PersonChip[], cards: Map<string, DivisionCard>, trunk: number): DivisionRoute[] {
  return placing.people.flatMap((p, i) => p.departments.flatMap(deptId => {
    const card = cards.get(deptId);
    return card ? [{ personId: p.id, deptId, pts: routeTo(chips[i]!, card, trunk), runs: placing.owners.get(deptId) === p.id }] : [];
  }));
}

const shift = (pts: Point[], dx: number, dy: number): Point[] => pts.map(([x, y]) => [x + dx, y + dy]);
const shiftRect = <R extends Rect>(r: R, dx: number, dy: number): R => ({ ...r, x: r.x + dx, y: r.y + dy });

/* The division moved by dx, dy, every part of it alike. */
export function moveDivision(l: DivisionLayout, dx: number, dy: number): DivisionLayout {
  return {
    ...l,
    frame: shiftRect(l.frame, dx, dy),
    manager: l.manager && shiftRect(l.manager, dx, dy),
    entry: shift([l.entry], dx, dy)[0]!,
    managerWay: shift(l.managerWay, dx, dy),
    cards: l.cards.map(c => shiftRect(c, dx, dy)),
    lines: l.lines.map(x => ({ ...x, pts: shift(x.pts, dx, dy) })),
    chips: l.chips.map(c => shiftRect(c, dx, dy)),
    routes: l.routes.map(r => ({ ...r, pts: shift(r.pts, dx, dy) })),
  };
}

/* The frame, with the manager at its top on the side towards the hub and the cards in it, and the lines between them. */
function framed(division: DivisionInput, card: Size, towards: -1 | 1) {
  const ids = division.departmentIds;
  const lines = flowLines(ids, division.pipelines);
  const cols = Math.min(MAX_COLS, Math.max(MIN_COLS, Math.ceil(Math.sqrt(ids.length * WIDE))));
  const bands = grid(ids, columnsOf(ids, lines), cols);
  const top = HEADING + (division.manager ? MANAGER_H + GAP_Y : 0);
  const { cards, end } = placeCards(bands, card, top);
  const wide = Math.max(1, ...bands.map(band => band.length));
  const frame: Rect = { x: 0, y: 0, w: 2 * PAD + wide * card.w + (wide - 1) * GAP_X, h: Math.max(end, top) + PAD };
  const manager: Rect | null = division.manager ? { x: towards > 0 ? right(frame) - PAD - MANAGER_W : PAD, y: HEADING, w: MANAGER_W, h: MANAGER_H } : null;
  return { frame, cards, manager, lines };
}

/* Where the way from the hub comes into the frame: level with the manager, on to the side of him, or at the heading. */
function waysIn(frame: Rect, manager: Rect | null, towards: -1 | 1): Pick<DivisionLayout, 'entry' | 'managerWay'> {
  const entry: Point = [towards > 0 ? right(frame) : frame.x, manager ? midY(manager) : HEADING / 2];
  return { entry, managerWay: manager ? [entry, [towards > 0 ? right(manager) : manager.x, midY(manager)]] : [] };
}

/* The people on the far side of the frame and their lines, along a trunk halfway between them and the frame. */
function beside(placing: DivisionPlacing, cards: Map<string, DivisionCard>, frame: Rect): Pick<DivisionLayout, 'chips' | 'routes'> {
  const { chip, towards } = placing;
  const chips = placeChips(placing.people, cards, chip, towards > 0 ? -AWAY - chip.w : right(frame) + AWAY);
  return { chips, routes: routesOf(placing, chips, cards, towards > 0 ? -AWAY / 2 : right(frame) + AWAY / 2) };
}

/* Where everything of a division stands, from the top left of its block. */
export function divisionLayout(division: DivisionInput, placing: DivisionPlacing): DivisionLayout {
  const { frame, cards, manager, lines } = framed(division, placing.card, placing.towards);
  const byId = new Map(cards.map(c => [c.id, c]));
  const blocks: Rect[] = [...cards, ...(manager ? [manager] : [])];
  const drawn = lines.map(l => {
    const a = byId.get(l.from)!, b = byId.get(l.to)!;
    return { ...l, pts: lineOf(l, a, b, blocks.filter(r => r !== a && r !== b)) };
  });
  const { chips, routes } = beside(placing, byId, frame);
  const layout: DivisionLayout = {
    w: frame.w + (chips.length ? AWAY + placing.chip.w : 0),
    h: Math.max(frame.h, ...chips.map(bottom)),
    frame,
    manager,
    ...waysIn(frame, manager, placing.towards),
    cards,
    lines: drawn,
    chips,
    routes,
  };
  return placing.towards > 0 && chips.length ? moveDivision(layout, AWAY + placing.chip.w, 0) : layout;
}
