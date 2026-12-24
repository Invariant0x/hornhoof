import { tr } from "./labels";
import { rooms, sockets, resolveSelection, type Room, type Point, type Plan, type Link } from "./plan";
export const normals: Point[] = [
  [1, 0],
  [0, 1],
  [-1, 0],
  [0, -1],
];
const titles = [tr("спереди"), tr("слева"), tr("сзади"), tr("справа")];
export type Port = {
  key: string;
  id: number;
  point: Point;
  direction: number;
  peer?: number;
  title: string;
};
export type Attachment = Readonly<{
  id: number;
  parent: string;
  entry: string;
  gap: number;
  connections?: readonly { parent: string; entry: string }[];
}>;
export type Placement = Readonly<{
  joint: Attachment;
  room: Room;
  out: Port;
  entry: Port;
  link: Link;
  offers: readonly Connection[];
  additional: readonly Connection[];
  issue?: string;
}>;
function port(id: number, index: number, direction: number, point: Point, peer?: number): Port {
  return { id, key: id + "." + index, direction, point, peer, title: titles[direction]! };
}
// Plates which meet an integral short antechamber are measured at the
// habitable wall. The permanent pilot glazing has no forward connector.
function native(r: Room) {
  switch (r.id) {
    case 1:
      return [
        port(1, 0, 2, [-1.741, -0.551], 10),
        port(1, 1, 3, [2.627, -4.64], 2),
        port(1, 2, 1, [0.884, 0.19]),
      ];
    case 10:
      return [port(10, 0, 0, [-1.741, -0.551], 1), port(10, 1, 2, [-8.82, -2.5])];
    case 13:
      return [port(13, 0, 2, [2.5, 4.06]), port(13, 1, 0, [8.603, 4.72], 14)];
    case 17:
      return [port(17, 0, 0, [-0.555, 6.117]), port(17, 1, 1, [-2.7, 9.433], 12)];
  }
  return sockets.flatMap((l, i) => {
    if (l.builtIn || (l.a !== r.id && l.b !== r.id)) return [];
    const first = l.a === r.id;
    const point = first ? l.start : l.end;
    const alongX = l.start[0] !== l.end[0];
    const side = alongX ? (first ? 0 : 2) : first ? 1 : 3;
    return [port(r.id, i, side, point, first ? l.b : l.a)];
  });
}
export const portsById = new Map(rooms.map((r) => [r.id, native(r)]));
export const blueprint = (id: number) => rooms.find((r) => r.id === id)!;
export function rotated([x, y]: Point, turn: number): Point {
  const [c, s] = normals[turn]!;
  return [c * x - s * y, s * x + c * y];
}
export function relocate(room: Room, [x, y]: Point): Point {
  const src = room.source;
  if (!src) return [x, y];
  const [dx, dy] = rotated([x - src.x, y - src.y], room.turn ?? 0);
  return [room.x + dx, room.y + dy];
}
export function worldPort(r: Room, port: Port): Port {
  const direction = (port.direction + (r.turn ?? 0)) % 4;
  return { ...port, direction, title: titles[direction]!, point: relocate(r, port.point) };
}
type Rect = [number, number, number, number];
const bounds = (r: Room): Rect => [r.x - r.w / 2, r.y - r.d / 2, r.x + r.w / 2, r.y + r.d / 2];
const intersects = (a: Rect, b: Rect) =>
  Math.min(a[2], b[2]) - Math.max(a[0], b[0]) > 0.025 && Math.min(a[3], b[3]) - Math.max(a[1], b[1]) > 0.025;
export function spans(plan: Plan) {
  const boxes = plan.rooms.filter((r) => plan.ids.includes(r.id)).map(bounds);
  if (plan.hasGallery) boxes.push([-0.819, 0.191, 1.326, 5.078]);
  for (const link of plan.links) {
    const [x, y] = link.start,
      [a, b] = link.end;
    if (link.builtIn || Math.hypot(a - x, b - y) < 0.03) continue;
    const h = corridorHalf(link.outlet, link.inlet);
    const u = Math.abs(x - a) < 0.01 ? h : 0,
      v = u ? 0 : h;
    boxes.push([Math.min(a, x) - u, Math.min(b, y) - v, Math.max(a, x) + u, Math.max(b, y) + v]);
  }
  return boxes;
}
export function freePorts(plan: Plan): Port[] {
  const boxes = spans(plan);
  const result: Port[] = [];
  for (const id of plan.ids) {
    const r = plan.rooms.find((item) => item.id === id)!;
    for (const local of portsById.get(id)!) {
      if (plan.links.some((l) => l.inlet === local.key || l.outlet === local.key)) continue;
      if (!r.source) {
        if (local.peer && plan.base.includes(local.peer)) continue;
        if (id === 1 && local.direction === 1 && plan.hasGallery) continue;
        if ((id === 13 || id === 17) && !local.peer) continue;
      }
      const p = worldPort(r, local);
      const [dx, dy] = normals[p.direction]!;
      const x = p.point[0] + dx * 0.52,
        y = p.point[1] + dy * 0.52;
      if (boxes.some((b) => intersects(b, [x - 0.2, y - 0.2, x + 0.2, y + 0.2]))) continue;
      result.push(p);
    }
  }
  return result;
}
// Match two named physical ports. Rotation is a quarter-turn around the
// new room's own pivot; the selected point on the old room never moves.
export function place(plan: Plan, out: Port, entry: Port, metres: number): Placement {
  const src = blueprint(entry.id);
  const gap = Math.max(0, Math.min(5, precise(metres)));
  const turn = (out.direction + 2 - entry.direction + 4) % 4;
  const normal = normals[out.direction]!;
  const end: Point = [out.point[0] + normal[0] * gap, out.point[1] + normal[1] * gap];
  const delta = rotated([entry.point[0] - src.x, entry.point[1] - src.y], turn);
  const room = {
    ...src,
    x: end[0] - delta[0],
    y: end[1] - delta[1],
    w: turn % 2 ? src.d : src.w,
    d: turn % 2 ? src.w : src.d,
    turn,
    source: src,
  };
  const link: Link = {
    a: out.id,
    b: entry.id,
    start: out.point,
    end,
    normal,
    outlet: out.key,
    inlet: entry.key,
    custom: true,
  };
  const joint = { id: entry.id, parent: out.key, entry: entry.key, gap };
  const corridor = corridorBox(out.point, end, normal, corridorHalf(out.key, entry.key));
  const occupied = spans(plan);
  let issue: string | undefined;
  if (plan.ids.includes(room.id)) issue = tr("Этот отсек уже на корабле");
  else if (occupied.some((b) => intersects(b, bounds(room))))
    issue = tr("Нет места. Оттяните или поверните отсек");
  else if (gap && occupied.some((b) => intersects(b, corridor)))
    issue = tr("Переход перекрыт. Выберите другой шлюз");
  return { joint, room, out, entry, link, issue, offers: [], additional: [] };
}
export function attach(plan: Plan, p: Placement): Plan {
  if (p.issue) throw Error(p.issue);
  return {
    ...plan,
    rooms: plan.rooms.map((r) => (r.id === p.room.id ? p.room : r)),
    ids: [...plan.ids, p.room.id],
    links: [...plan.links, p.link, ...p.additional],
  };
}
// A free adjacent face can close a loop even if the fitted rooms have
// different widths. All geometry is derived from actual socket centres.
// A saved ship stores only the two port keys, never an unvalidated corridor.
export type Connection = Link & { normal: Point; outlet: string; inlet: string };
const tolerance = 0.00001;
const precise = (m: number) => Math.round(m * 10000) / 10000;
// The 1.25 m clear stern opening has a shallower external collar to clear both side modules.
export function corridorHalf(...keys: (string | undefined)[]): number {
  return keys.includes("1.0") ? 0.74 : 0.825;
}
function corridorBox(start: Point, end: Point, normal: Point, half = corridorHalf()): Rect {
  const rx = half * Math.abs(normal[1]),
    ry = half * Math.abs(normal[0]);
  return [
    Math.min(start[0], end[0]) - rx,
    Math.min(start[1], end[1]) - ry,
    Math.max(start[0], end[0]) + rx,
    Math.max(start[1], end[1]) + ry,
  ];
}

function neighbours(p: Placement, existing: readonly Port[]) {
  return portsById.get(p.room.id)!.flatMap((local) => {
    if (local.key === p.entry.key) return [];
    const end = worldPort(p.room, local);
    return existing.flatMap((start) => {
      if (start.id === p.out.id || (start.direction + 2) % 4 !== end.direction) return [];
      const normal = normals[start.direction]!;
      const u = end.point[0] - start.point[0],
        v = end.point[1] - start.point[1];
      const length = u * normal[0] + v * normal[1],
        lateral = u * normal[1] - v * normal[0];
      return [{ start, end, normal, length, lateral }];
    });
  });
}
function matching(plan: Plan, p: Placement, existing: readonly Port[]) {
  if (p.issue) return [];
  const occupied = spans(plan);
  occupied.push(
    corridorBox(p.link.start, p.link.end, p.link.normal!, corridorHalf(p.link.outlet, p.link.inlet)),
    bounds(p.room),
  );
  const offers: Connection[] = [];
  for (const { start, end, normal, length, lateral } of neighbours(p, existing).sort(
    (a, b) => a.length - b.length,
  )) {
    if (length < -tolerance || length > 5 + tolerance || Math.abs(lateral) > tolerance) continue;
    if (offers.some((l) => l.outlet === start.key || l.inlet === end.key)) continue;
    const reach = corridorBox(start.point, end.point, normal, corridorHalf(start.key, end.key));
    if (occupied.some((rect) => intersects(rect, reach))) continue;
    occupied.push(reach);
    offers.push({
      a: start.id,
      b: p.room.id,
      start: start.point,
      end: end.point,
      normal,
      outlet: start.key,
      inlet: end.key,
      custom: true,
    });
  }
  return offers;
}
function connected(p: Placement, offers: readonly Connection[], use: readonly Connection[]): Placement {
  const { connections: _, ...base } = p.joint;
  return {
    ...p,
    offers,
    additional: use,
    joint: use.length
      ? { ...base, connections: use.map((l) => ({ parent: l.outlet, entry: l.inlet })) }
      : base,
  };
}
export function chooseConnections(p: Placement, skipped: ReadonlySet<string>) {
  return connected(
    p,
    p.offers,
    p.offers.filter((l) => !skipped.has(l.outlet)),
  );
}

// Drag in whole metres unless an opposing port lines up in between. A small
// capture interval lets the player deliberately slide past the magnet.
export function previewDock(
  plan: Plan,
  out: Port,
  entry: Port,
  metres: number,
  skipped: ReadonlySet<string> = new Set(),
  ports = freePorts(plan),
): Placement {
  const target = Math.max(0, Math.min(5, metres));
  const standard = place(plan, out, entry, Math.round(target));
  const [dx, dy] = normals[out.direction]!;
  const anchors = new Set<number>();
  for (const { start, normal, length, lateral } of neighbours(standard, ports)) {
    if (skipped.has(start.key)) continue;
    const change = dx * normal[1] - dy * normal[0];
    // A parallel connection can also meet at a flush face.
    const delta =
      change !== 0
        ? -lateral / change
        : Math.abs(lateral) < tolerance
          ? -length / (dx * normal[0] + dy * normal[1])
          : NaN;
    const at = precise(standard.joint.gap + delta);
    if (at >= 0 && at <= 5 && Math.abs(at - target) <= 0.36) anchors.add(at);
  }
  for (const gap of [...anchors].sort((a, b) => Math.abs(target - a) - Math.abs(target - b))) {
    const p = place(plan, out, entry, gap);
    const offers = matching(plan, p, ports);
    if (offers.some((l) => !skipped.has(l.outlet))) return chooseConnections({ ...p, offers }, skipped);
  }
  const offers = matching(plan, standard, ports);
  return chooseConnections({ ...standard, offers }, skipped);
}

export function resolveJoint(plan: Plan, joint: Attachment) {
  const ports = freePorts(plan);
  const out = ports.find((port) => port.key === joint.parent);
  const entry = portsById.get(joint.id)?.find((port) => port.key === joint.entry);
  if (
    !out ||
    !entry ||
    !Number.isFinite(joint.gap) ||
    precise(joint.gap) !== joint.gap ||
    joint.gap < 0 ||
    joint.gap > 5
  )
    throw Error(tr("Стык недоступен"));
  const p = place(plan, out, entry, joint.gap);
  // No implicit new doors on an old save or after a manual opt-out.
  if (!joint.connections?.length) return p;
  const offers = matching(plan, p, ports);
  const use = offers.filter((l) =>
    joint.connections!.some((k) => k.parent === l.outlet && k.entry === l.inlet),
  );
  if (use.length !== joint.connections.length) throw new Error(tr("Дополнительный проход недоступен"));
  return connected(p, offers, use);
}
export function restorePlan(ids: readonly number[], attached: readonly Attachment[]): Plan {
  if (attached.length >= rooms.length) throw Error(tr("Лишние отсеки"));
  const custom = new Set(attached.map((j) => j.id));
  let plan = resolveSelection(ids.filter((id) => !custom.has(id)));
  for (const joint of attached) plan = attach(plan, resolveJoint(plan, joint));
  if (plan.ids.length !== ids.length || !ids.every((id) => plan.ids.includes(id)))
    throw Error(tr("Состав корабля изменён"));
  return plan;
}
export function fits(plan: Plan, id: number, ports = freePorts(plan)) {
  const candidates: Placement[] = [];
  for (const out of ports) {
    const entries = portsById.get(id)!;
    const preferred = [...entries].sort((a, b) => Number(a.peer !== out.id) - Number(b.peer !== out.id));
    outer: for (let gap = 0; gap <= 5; gap++)
      for (const entry of preferred) {
        const p = place(plan, out, entry, gap);
        if (!p.issue) {
          candidates.push(p);
          break outer;
        }
      }
  }
  return candidates;
}
