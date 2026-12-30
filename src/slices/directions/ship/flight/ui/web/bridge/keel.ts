import rules from "../../../../shipyard/contract/keel.json";
import type { Attachment, Connection, Placement, Port } from "./docking";
import { bounds, corridorBox, intersects, normals, precise, type Rect } from "./footprint";
import { tr } from "./labels";
import { rooms, type Plan, type Link, type Point, type Room } from "./plan";
import {
  acrossPassage, endPorts, fixedRooms, floorSpan, homeX, isPassage,
  onRun, passageHatch, passageWall, projectedPorts,
} from "./passages";

export const fittedPlan = (plan: Plan) => plan.links.some((link) => isPassage(link.a));
export const validSide = (v?: number): v is number =>
  typeof v === "number" && v >= rules.minSide && v <= rules.maxSide;

// The two outer runs have usable ends. No floor may overhang the bow or hold.
const inside = ([x0, , x1]: Rect) =>
  homeX - x1 >= -rules.cabin.w / 2 - 1e-6 &&
  homeX - x0 <= rules.stern + rules.sleeve + rules.hold.w + 1e-6;

const overlaps = (a: Rect, b: Rect) => intersects(a, b, rules.touch);
const passage = (l: Link, half: number) => corridorBox(l.start, l.end, l.normal!, half);
const installed = (plan: Plan) => plan.rooms.filter((room) => room.id > 1 && plan.ids.includes(room.id));

function blocked(link: Link, occupied: Rect[], links: readonly Link[]) {
  const narrow = passage(link, rules.crossing);
  const wide = passage(link, rules.corridor);
  return !inside(narrow) || acrossPassage(narrow, link.a) ||
    occupied.some((other) => overlaps(other, wide)) ||
    links.some((l) => overlaps(passage(l, rules.crossing), narrow));
}

function obstruction(plan: Plan, occupied: Rect[], room: Room, link: Link, station?: number) {
  const box = bounds(room);
  if (!inside(box) || floorSpan(occupied, box) > rules.worldSpan ||
      (station !== undefined && !onRun(station)))
    return tr("За пределами корпуса. Сдвиньте или уменьшите отсек");
  if (acrossPassage(box) || occupied.some((other) => intersects(other, box, -rules.walls + 1e-9)) ||
      plan.links.some((l) => overlaps(passage(l, rules.corridor), box)))
    return tr("Нет места. Оттяните или поверните отсек");
  if (blocked(link, occupied, plan.links))
    return tr("Переход перекрыт. Выберите другой шлюз");
}

export function roomHatches(plan: Plan): Port[] {
  const taken = new Set(plan.links.flatMap((l) => [l.outlet, l.inlet]));
  return installed(plan).flatMap((r) => normals.flatMap((_, wall) => {
    const key = r.id + "." + wall;
    if (taken.has(key) || r.closed?.includes(wall)) return [];
    const direction = (wall + r.turn!) % 4;
    const [nx, ny] = normals[direction]!;
    const point: Point = [r.x + nx * r.w / 2, r.y + ny * r.d / 2];
    return [{ id: r.id, key, direction, point }];
  }));
}

export function fixedHatches(plan: Plan) {
  const ends = endPorts.filter((end) => !plan.links.some((l) => l.outlet === end.key));
  return [...ends, ...roomHatches(plan)];
}

function outlet(plan: Plan, { station, parent }: Attachment) {
  const wall = passageWall(parent);
  if (wall) {
    if (station !== undefined && Number.isFinite(station) && station > 0) return passageHatch(wall, station);
  } else if (station === undefined) {
    return fixedHatches(plan).find((p) => p.key === parent);
  }
}

// Signed distance between opposed faces, measured after the fixed sleeve.
// A port on a built room must already be on the same axis.
export function facing(room: Room, port: Port) {
  const [nx, ny] = normals[port.direction]!;
  const end: Point = [room.x - nx * room.w / 2, room.y - ny * room.d / 2];
  const dx = end[0] - port.point[0], dy = end[1] - port.point[1];
  if (Math.abs(dx * ny - dy * nx) > 1e-6) return;
  return { end, gap: dx * nx + dy * ny - rules.sleeve };
}

export function oppositePorts(plan: Plan, room: Room) {
  return [...projectedPorts(room.x, room.y), ...fixedHatches(plan)];
}

function offersFor(plan: Plan, occupied: Rect[], room: Room, link: Link) {
  const offers: Connection[] = [];
  const used = [...plan.links, link];
  for (const port of oppositePorts(plan, room)) {
    if (port.id === link.a) continue;
    const wall = (port.direction + 6 - room.turn!) % 4;
    const inlet = room.id + "." + wall;
    if (inlet === link.inlet || offers.some((l) => l.inlet === inlet || l.a === port.id)) continue;
    const face = facing(room, port);
    if (!face || face.gap < -1e-6 || face.gap > 5 + 1e-6) continue;
    const candidate = {
      a: port.id, b: room.id, start: port.point, end: face.end, normal: normals[port.direction]!,
      outlet: port.key, inlet, gap: Math.max(0, Math.min(5, face.gap)), custom: true,
    };
    if (blocked(candidate, occupied, used)) continue;
    offers.push(candidate);
    used.push(candidate);
  }
  return offers;
}

// Never infer a new door from a receipt. Keep the saved order of the pairs.
function restoreConnections(offers: Connection[], { connections = [], closed }: Attachment) {
  if (!Array.isArray(connections) || connections.length > 3)
    throw Error(tr("Дополнительный проход недоступен"));
  const use = new Set<Connection>();
  for (const pair of connections) {
    const link = offers.find((l) => l.outlet === pair?.parent && l.inlet === pair.entry);
    if (!link || use.has(link) || closed?.includes(Number(link.inlet.split(".")[1])))
      throw Error(tr("Дополнительный проход недоступен"));
    use.add(link);
  }
  return [...use];
}

const validGap = (gap: number) => gap >= 0 && gap <= 5 && gap === precise(gap);

function validClosures(closed: Attachment["closed"], inlet: number) {
  return closed === undefined || (Array.isArray(closed) && closed.length <= 3 &&
    closed.every((wall) => Number.isInteger(wall) && wall >= 0 && wall < 4 && wall !== inlet) &&
    new Set(closed).size === closed.length);
}

// Stored side lengths are local to the room. The scene and overlap checks use
// world extents. A quarter turn changes the inlet as well as the footprint.
export function resolveFit(plan: Plan, joint: Attachment): Placement {
  const { id, w, d, entry, gap } = joint;
  const model = rooms.find((r) => r.id === id && id > 1);
  const inlet = normals.findIndex((_, i) => entry === id + "." + i);
  if (!model || !validClosures(joint.closed, inlet) || !validSide(w) || !validSide(d) || inlet < 0 ||
      !validGap(gap) || (plan.ids.length > 1 && !fittedPlan(plan)))
    throw Error(tr("Стык недоступен"));
  const out = outlet(plan, joint);
  if (!out) throw Error(tr("Стык недоступен"));
  const turn = (out.direction + 6 - inlet) % 4;
  const normal = normals[out.direction]!;
  const [nx, ny] = normal;
  const start = out.point;
  const end: Point = [start[0] + nx * (gap + rules.sleeve), start[1] + ny * (gap + rules.sleeve)];
  const width = turn % 2 ? d : w, depth = turn % 2 ? w : d;
  const room = {
    id, name: model.name, w: width, d: depth, turn,
    ...(joint.closed?.length ? { closed: joint.closed } : {}),
    x: end[0] + nx * width / 2, y: end[1] + ny * depth / 2,
  };
  const link = { a: out.id, b: id, start, end, normal, gap, outlet: out.key, inlet: entry, custom: true };
  const occupied = [...fixedRooms, ...installed(plan).map(bounds)];
  const issue = plan.ids.includes(id) ? tr("Этот отсек уже на корабле") :
    obstruction(plan, occupied, room, link, joint.station);
  const offers = issue ? [] : offersFor(plan, occupied, room, link);
  return {
    room, joint, out, link, entry: { id, key: entry, point: end, direction: inlet },
    issue, offers, additional: restoreConnections(offers, joint),
  };
}
