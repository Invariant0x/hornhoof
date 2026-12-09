import type { DivisionLink, DivisionPipeline } from '@hornhoof/protocol/divisions';
import { describe, expect, it } from 'vitest';
import { divisionLayout, moveDivision, type DivisionInput, type DivisionLayout, type DivisionPlacing } from '../src/map-divisions';
import type { Rect } from '../src/ui/ortho';
import type { Point } from '../src/ui/wires';

/* #2477: a division of the company map is a frame with its project manager at the top, on the side towards the hub, and its
   departments as the map's cards, in columns by their place in the division's pipelines; the people who run them stand
   outside it, with a line to each department they run or reach. It reads at three departments and at fifty. Made-up names. */
const CARD = { w: 280, h: 160 }, CHIP = { w: 156, h: 48 };
const right = (r: Rect) => r.x + r.w, bottom = (r: Rect) => r.y + r.h;
const midY = (r: Rect) => r.y + r.h / 2;
const overlap = (a: Rect, b: Rect) => a.x < right(b) && b.x < right(a) && a.y < bottom(b) && b.y < bottom(a);
const inside = (a: Rect, b: Rect) => a.x >= b.x && a.y >= b.y && right(a) <= right(b) && bottom(a) <= bottom(b);
const onEdge = ([x, y]: Point, r: Rect) =>
  ((x === r.x || x === right(r)) && y >= r.y && y <= bottom(r)) || ((y === r.y || y === bottom(r)) && x >= r.x && x <= right(r));
const square = (pts: Point[]) => pts.slice(1).every((p, i) => p[0] === pts[i]![0] || p[1] === pts[i]![1]);
const through = (a: Point, b: Point, r: Rect) =>
  Math.max(a[0], b[0]) > r.x && Math.min(a[0], b[0]) < right(r) && Math.max(a[1], b[1]) > r.y && Math.min(a[1], b[1]) < bottom(r);
const crosses = (pts: Point[], rects: Rect[]) => pts.slice(1).some((b, i) => rects.some(r => through(pts[i]!, b, r)));

/* The blocks of a division a line may not run through: every card, the manager and every person's chip. */
const blocks = (l: DivisionLayout): (Rect & { id: string })[] => [...l.cards, ...(l.manager ? [{ ...l.manager, id: 'manager' }] : []), ...l.chips];
const cardOf = (l: DivisionLayout, id: string) => l.cards.find(c => c.id === id)!;

/* What breaks a division as drawn: blocks on one another, a card or the manager out of the frame, a person inside it, and a
   line that is not square, does not end on its two blocks or runs through another. */
function broken(l: DivisionLayout): string[] {
  const out: string[] = [];
  const all = blocks(l);
  all.forEach((a, i) => all.slice(i + 1).forEach(b => overlap(a, b) && out.push(`${a.id} on ${b.id}`)));
  for (const r of [...l.cards, ...(l.manager ? [l.manager] : [])]) if (!inside(r, l.frame)) out.push(`${'id' in r ? r.id : 'manager'} out of the frame`);
  for (const c of l.chips) if (overlap(c, l.frame)) out.push(`${c.id} inside the frame`);
  if (!all.every(r => inside(r, { x: 0, y: 0, w: l.w, h: l.h })) || !inside(l.frame, { x: 0, y: 0, w: l.w, h: l.h })) out.push('out of the block');
  const ends = (pts: Point[], a: Rect & { id: string }, b: Rect & { id: string }, name: string) => {
    if (!square(pts)) out.push(`${name} not square`);
    if (!onEdge(pts[0]!, a) || !onEdge(pts.at(-1)!, b)) out.push(`${name} does not end on its blocks`);
    if (crosses(pts, all.filter(r => r !== a && r !== b))) out.push(`${name} runs through a block`);
  };
  for (const line of l.lines) ends(line.pts, cardOf(l, line.from), cardOf(l, line.to), `${line.kind} ${line.from}-${line.to}`);
  for (const r of l.routes) ends(r.pts, cardOf(l, r.deptId), l.chips.find(c => c.id === r.personId)!, `${r.personId}-${r.deptId}`);
  return out;
}

const pipeline = (stages: [string, string][], links: [string, string, DivisionLink['kind']][]): DivisionPipeline =>
  ({ id: 'p1', name: 'Campaign', isDefault: true, stages: stages.map(([id, departmentId]) => ({ id, departmentId, name: id })), links: links.map(([from, to, kind]) => ({ from, to, kind })) });
const placing = (over: Partial<DivisionPlacing> = {}): DivisionPlacing => ({ card: CARD, chip: CHIP, towards: 1, people: [], owners: new Map(), ...over });

/* Marketing's campaign: Management briefs, Content writes, Video films and Content publishes; Video sends the script back. */
const CAMPAIGN = pipeline(
  [['brief', 'management'], ['text', 'content'], ['video', 'video'], ['publish', 'content']],
  [['brief', 'text', 'next'], ['text', 'video', 'next'], ['video', 'publish', 'next'], ['video', 'text', 'return']],
);
const MARKETING: DivisionInput = { departmentIds: ['content', 'video', 'management'], pipelines: [CAMPAIGN], manager: true };

/* Fifty departments: the first four in a pipeline with a branch, the rest in none; ten people run five each. */
const FIFTY = Array.from({ length: 50 }, (_, i) => `d${i + 1}`);
const BIG: DivisionInput = {
  departmentIds: FIFTY, manager: true,
  pipelines: [pipeline([['s1', 'd1'], ['s2', 'd2'], ['s3', 'd3'], ['s4', 'd4']], [['s1', 's2', 'next'], ['s1', 's3', 'next'], ['s2', 's4', 'next'], ['s3', 's4', 'next'], ['s4', 's2', 'return']])],
};
const RUNNERS = Array.from({ length: 10 }, (_, k) => ({ id: `r${k + 1}`, departments: FIFTY.slice(k * 5, k * 5 + 5) }));
const OWNERS = new Map(FIFTY.map((id, i) => [id, `r${Math.floor(i / 5) + 1}`]));

describe('a division on the company map (#2477)', () => {
  it('stands three departments in the order of its pipeline, with a line for each hand-off and one under the row for the return', () => {
    const l = divisionLayout(MARKETING, placing());
    expect(broken(l)).toEqual([]);
    const [management, content, video] = ['management', 'content', 'video'].map(id => cardOf(l, id));
    expect(management!.x).toBeLessThan(content!.x);
    expect(content!.x).toBeLessThan(video!.x);
    expect(new Set([management!.y, content!.y, video!.y]).size).toBe(1);
    /* Video hands its work on to Content again: that closes a loop, so it is drawn back like the return. */
    expect(l.lines.map(x => `${x.kind} ${x.from}-${x.to}`)).toEqual(['next management-content', 'next content-video', 'return video-content']);
    const back = l.lines.find(x => x.kind === 'return')!;
    expect(Math.max(...back.pts.map(p => p[1]))).toBeGreaterThan(bottom(video!));
    /* The hand-offs run straight between the cards, out of one side and into the other. */
    expect(l.lines.find(x => x.from === 'content')!.pts).toEqual([[right(content!), midY(content!)], [video!.x, midY(video!)]]);
  });

  it("finds the pipeline's return from where it starts, whatever order the company keeps its departments in", () => {
    for (const departmentIds of [['video', 'content', 'management'], ['management', 'video', 'content'], ['video', 'management', 'content']]) {
      const l = divisionLayout({ ...MARKETING, departmentIds }, placing());
      expect(broken(l)).toEqual([]);
      const [management, content, video] = ['management', 'content', 'video'].map(id => cardOf(l, id));
      expect(management!.x).toBeLessThan(content!.x);
      expect(content!.x).toBeLessThan(video!.x);
      expect(l.lines.map(x => `${x.kind} ${x.from}-${x.to}`)).toEqual(['next management-content', 'next content-video', 'return video-content']);
    }
  });

  it('puts its manager at the top on the side towards the hub, where the way from the hub comes in', () => {
    const toRight = divisionLayout(MARKETING, placing({ towards: 1 }));
    expect(right(toRight.manager!)).toBeGreaterThan(toRight.frame.x + toRight.frame.w / 2);
    expect(toRight.entry).toEqual([right(toRight.frame), midY(toRight.manager!)]);
    expect(toRight.managerWay).toEqual([toRight.entry, [right(toRight.manager!), midY(toRight.manager!)]]);
    const toLeft = divisionLayout(MARKETING, placing({ towards: -1 }));
    expect(toLeft.manager!.x).toBeLessThan(toLeft.frame.x + toLeft.frame.w / 2);
    expect(toLeft.entry).toEqual([toLeft.frame.x, midY(toLeft.manager!)]);
    expect(Math.max(...toLeft.cards.map(c => c.y))).toBe(Math.max(...toRight.cards.map(c => c.y)));
  });

  it('takes the way from the hub to its frame where it has no manager yet', () => {
    const l = divisionLayout({ ...MARKETING, manager: false }, placing());
    expect(l.manager).toBeNull();
    expect(l.managerWay).toEqual([]);
    expect(l.entry[0]).toBe(right(l.frame));
    expect(l.entry[1]).toBeLessThan(Math.min(...l.cards.map(c => c.y)));
  });

  it('stands the people who run its departments outside it on the far side, each with a line to each department, apart from those who only reach one', () => {
    const owners = new Map([['content', 'ana'], ['video', 'ana'], ['management', 'max']]);
    const people = [{ id: 'ana', departments: ['content', 'video'] }, { id: 'max', departments: ['management', 'content'] }];
    const l = divisionLayout(MARKETING, placing({ people, owners }));
    expect(broken(l)).toEqual([]);
    expect(l.chips.map(c => c.id)).toEqual(['ana', 'max']);
    for (const c of l.chips) expect(right(c)).toBeLessThanOrEqual(l.frame.x);
    expect(l.routes.map(r => `${r.personId}-${r.deptId} ${r.runs ? 'runs' : 'reaches'}`).sort()).toEqual(['ana-content runs', 'ana-video runs', 'max-content reaches', 'max-management runs']);
    const mirrored = divisionLayout(MARKETING, placing({ people, owners, towards: -1 }));
    expect(broken(mirrored)).toEqual([]);
    for (const c of mirrored.chips) expect(c.x).toBeGreaterThanOrEqual(right(mirrored.frame));
  });

  it('reads at fifty departments: a branch stands in one column, the rest in rows under the pipeline, and nothing lies on anything', () => {
    const l = divisionLayout(BIG, placing({ people: RUNNERS, owners: OWNERS }));
    expect(broken(l)).toEqual([]);
    expect(l.cards).toHaveLength(50);
    const [d1, d2, d3, d4] = ['d1', 'd2', 'd3', 'd4'].map(id => cardOf(l, id));
    expect(d2!.x).toBe(d3!.x);
    expect(d1!.x).toBeLessThan(d2!.x);
    expect(d4!.x).toBeGreaterThan(d2!.x);
    const pipelineBottom = Math.max(...[d1, d2, d3, d4].map(c => bottom(c!)));
    expect(l.cards.filter(c => !['d1', 'd2', 'd3', 'd4'].includes(c.id)).every(c => c.y > pipelineBottom)).toBe(true);
    /* No wider than eight cards, so the whole of it fits a screen far more than two columns of twenty-five do. */
    expect(new Set(l.cards.map(c => c.x)).size).toBeLessThanOrEqual(8);
    expect(l.routes).toHaveLength(50);
    expect(l.routes.every(r => r.runs)).toBe(true);
  });

  it('keeps a pipeline longer than a row in bands, and any number of departments of any names apart', () => {
    const ids = Array.from({ length: 100 }, (_, i) => `x-${(i * 7919) % 1000}`);
    const stages = ids.slice(0, 12).map((id, i): [string, string] => [`s${i}`, id]);
    const links = stages.slice(1).map(([id], i): [string, string, 'next'] => [stages[i]![0], id, 'next']);
    const l = divisionLayout({ departmentIds: ids, pipelines: [pipeline(stages, links)], manager: true }, placing({ towards: -1 }));
    expect(broken(l)).toEqual([]);
    expect(new Set(ids.slice(0, 12).map(id => cardOf(l, id).y)).size).toBeGreaterThan(1);
  });

  it('moves as one block', () => {
    const l = divisionLayout(MARKETING, placing({ people: [{ id: 'ana', departments: ['content'] }], owners: new Map([['content', 'ana']]) }));
    const moved = moveDivision(l, 100, -40);
    expect(moved.frame).toEqual({ ...l.frame, x: l.frame.x + 100, y: l.frame.y - 40 });
    expect(moved.cards[0]).toEqual({ ...l.cards[0]!, x: l.cards[0]!.x + 100, y: l.cards[0]!.y - 40 });
    expect(moved.entry).toEqual([l.entry[0] + 100, l.entry[1] - 40]);
    expect(moved.routes[0]!.pts[0]).toEqual([l.routes[0]!.pts[0]![0] + 100, l.routes[0]!.pts[0]![1] - 40]);
    expect(moved.lines[0]!.pts[0]).toEqual([l.lines[0]!.pts[0]![0] + 100, l.lines[0]!.pts[0]![1] - 40]);
  });
});
