import rules from "../../../../shipyard/contract/keel.json";
import { chooseConnections, type Attachment, type Placement, type Port } from "./docking";
import { corridorBox, normals, precise } from "./footprint";
import { facing, fittedPlan, fixedHatches, oppositePorts, resolveFit, validSide } from "./keel";
import {
  crossbars, firstStation, homeX, lastStation, middle,
  nearestWall, onRun, passageHatch, passageWall, passageWalls,
} from "./passages";
import type { Plan, Point } from "./plan";

export type Dimensions = { w: number; d: number };
export type FitChange =
  | { w: number } | { d: number } | { gap: number } | { rotate: true }
  | { station: number } | { parent: string } | { point: Point; edge?: number } | { toggleHatch: number };

const clamp = (v: number, min: number, max: number) => Math.max(min, Math.min(max, v));
const inlet = (id: number, out: Port, turn: number) => id + "." + ((out.direction + 6 - turn) % 4);
const stationAt = (x: number) => precise(clamp(homeX - x, firstStation, lastStation));

// The occupied wall must always have an entrance, even when a turn or a
// change of parent brings a previously sealed local wall to the passage.
function openings(closed: Attachment["closed"], entry: string) {
  const keep = closed?.filter((wall) => !entry.endsWith("." + wall));
  return keep?.length ? { closed: keep } : {};
}

function atHatch(plan: Plan, id: number, size: Dimensions, out: Port, turn: number, gap: number, closed?: Attachment["closed"]) {
  const entry = inlet(id, out, turn);
  const joint: Attachment = {
    id, w: size.w, d: size.d, gap, parent: out.key, entry, ...openings(closed, entry),
    ...(passageWall(out.key) ? { station: stationAt(out.point[0]) } : {}),
  };
  return resolveFit(plan, joint);
}

// Test the preferred midpoint and both limits of each available stretch.
// This also finds pockets narrower than a metre between occupied intervals.
function stations(plan: Plan, half: number) {
  const places = new Set([middle, firstStation, lastStation]);
  for (const r of plan.rooms) {
    if (r.id === 1 || !plan.ids.includes(r.id)) continue;
    const offset = half + r.w / 2 + rules.walls;
    places.add(homeX - r.x + offset).add(homeX - r.x - offset);
  }
  const joints = plan.links.map((l) => corridorBox(l.start, l.end, l.normal!, rules.corridor));
  for (const [x0, , x1] of [...crossbars, ...joints]) {
    places.add(homeX - x0 + half).add(homeX - x1 - half);
  }
  return places;
}

// Search once for the shape. Changing specialisation does not change its footprint.
export function firstFit(plan: Plan, id: number, size: Dimensions) {
  if (!validSide(size.w) || !validSide(size.d) || (plan.ids.length > 1 && !fittedPlan(plan))) return;
  const turns = size.w === size.d ? [0] : [0, 1];
  const choices = turns.map((turn) => stations(plan, (turn ? size.d : size.w) / 2));
  for (const wall of passageWalls) {
    for (const turn of turns) {
      for (const at of choices[turn]!) {
        const trial = atHatch(plan, id, size, passageHatch(wall, at), turn, 0);
        if (!trial.issue) return trial;
      }
    }
  }
  for (const out of fixedHatches(plan)) {
    for (const turn of turns) {
      const trial = atHatch(plan, id, size, out, turn, 0);
      if (!trial.issue) return trial;
    }
  }
}

// A free wall attracts the pointer along its centreline. Away from the walls,
// the point slides continuously along the nearest wall of any longitudinal passage.
function move(plan: Plan, p: Placement, [x, y]: Point) {
  const wall = nearestWall(y);
  let out = passageHatch(wall, stationAt(x));
  const distance = (port: Port) => {
    const [nx, ny] = normals[port.direction]!;
    const dx = x - port.point[0], dy = y - port.point[1];
    const depth = nx ? p.room.w : p.room.d;
    return {
      gap: nx * dx + ny * dy - depth / 2 - rules.sleeve,
      across: Math.abs(nx * dy - ny * dx),
      forward: nx * dx + ny * dy,
    };
  };
  // The passage itself is an unambiguous touch target, even when a nearby
  // room has a free hatch facing the other way.
  const alongside = onRun(homeX - x);
  const onPassage = alongside && (y - wall.y) * wall.sign <= 0;
  // Opposite passages can reach the same centre. A slide along the
  // current wall must not silently turn a sealed hatch into the entrance.
  if (alongside && !onPassage && p.joint.station !== undefined && wall.key !== p.out.key) {
    const gap = precise(distance(p.out).gap);
    if (gap >= 0 && gap <= 5) {
      const same = resolveFit(plan, { ...p.joint, station: stationAt(x), gap });
      if (!same.issue) return same;
    }
  }
  let nearest = Infinity;
  for (const hatch of onPassage ? [] : fixedHatches(plan)) {
    const { gap, across, forward } = distance(hatch);
    if (across > 1.6 || gap > 5.5 || forward < -0.6) continue;
    const score = Math.hypot(across, Math.min(0, gap));
    if (score < nearest) {
      nearest = score;
      out = hatch;
    }
  }
  const gap = precise(clamp(distance(out).gap, 0, 5));
  return atHatch(plan, p.room.id, { w: p.joint.w!, d: p.joint.d! }, out, p.room.turn!, gap, p.joint.closed);
}

export const localWall = (p: Placement, edge: number) => (edge + 4 - p.room.turn!) % 4;
const isEdge = (edge: number) => Number.isInteger(edge) && edge >= 0 && edge < 4;

// A crossing can only be a secondary approach. The new primary must also
// reproduce the same face at the order's four-decimal gap precision.
export function replacement(p: Placement) {
  return p.additional.find((l) =>
    !rules.crossings.some((c) => c.id === l.a) && Math.abs(precise(l.gap!) - l.gap!) < 1e-8);
}

function changeEntrance(plan: Plan, p: Placement) {
  const other = replacement(p);
  if (!other) return p;
  const { station, ...joint } = p.joint;
  const next = resolveFit(plan, {
    ...joint, parent: other.outlet, entry: other.inlet, gap: precise(other.gap!),
    closed: [...(joint.closed ?? []), p.entry.direction].sort(),
    ...(passageWall(other.outlet) ? { station: station ?? homeX - p.room.x } : {}),
  });
  const shift = Math.hypot(next.room.x - p.room.x, next.room.y - p.room.y);
  return next.issue || shift > 1e-6 ? p : next;
}

function toggleHatch(plan: Plan, p: Placement, edge: number) {
  if (!isEdge(edge)) return p;
  const wall = localWall(p, edge);
  if (wall === p.entry.direction) return changeEntrance(plan, p);
  const { closed, ...joint } = p.joint;
  const walls = new Set(closed);
  const inlet = joint.id + "." + wall;
  const available = p.offers.some((l) => l.inlet === inlet) && !p.additional.some((l) => l.inlet === inlet);
  if (!walls.delete(wall) && !available) walls.add(wall);
  return resolveFit(plan, walls.size ? { ...joint, closed: [...walls].sort() } : joint);
}

// Catch a small undershoot or a drag onto the facing corridor. Stop at the
// habitable wall so the sleeve, not the room floor, spans the last 72 cm.
function contact(plan: Plan, p: Placement, edge: number, reach: number, half: number) {
  if (p.joint.closed?.includes(localWall(p, edge))) return;
  for (const port of oppositePorts(plan, p.room)) {
    if (port.id === p.out.id || (port.direction + 2) % 4 !== edge) continue;
    const face = facing(p.room, port);
    if (!face) continue;
    const target = half + face.gap;
    const extra = reach - target;
    if (extra > rules.sleeve + rules.face || extra < -.25 || (extra < 0 && reach <= half)) continue;
    return { target, outlet: port.key };
  }
}

// The worker unprojects onto the actual deck. The connected wall slides the
// sleeve, the opposite wall grows away from it. A side wall follows the hand:
// only on a passage may its hatch move to keep the far wall fixed.
function stretch(plan: Plan, p: Placement, edge: number, [x,y]: Point) {
  if (!isEdge(edge)) return p;
  const { joint, room, out } = p;
  if (edge === (out.direction + 2) % 4) {
    const [nx,ny] = normals[out.direction]!;
    const distance = nx * (x - out.point[0]) + ny * (y - out.point[1]);
    const gap = precise(clamp(distance - rules.sleeve, 0, 5));
    return resolveFit(plan, { ...joint, gap });
  }
  const [nx,ny] = normals[edge]!;
  const size = localWall(p, edge) % 2 ? "d" : "w";
  const half = joint[size]! / 2;
  const reach = nx * (x - room.x) + ny * (y - room.y);
  const side = edge !== out.direction;
  const fixedCentre = side && joint.station === undefined;
  // A moving side shifts the centre by half the change. After rounding
  // that station, measure back to the exact target to keep the sleeve flush.
  const resized = (distance: number, snap: boolean) => {
    const wanted = clamp(fixedCentre ? 2 * distance : half + distance, rules.minSide, rules.maxSide);
    const span = snap ? precise(wanted) : Math.round(wanted * 1000) / 1000;
    const next = { ...joint, [size]: span };
    if (side && joint.station !== undefined) {
      next.station = stationAt(room.x + nx * (span / 2 - half));
      const shift = nx * (homeX - next.station - room.x);
      if (snap) next[size] = clamp(precise(2 * (distance - shift)), rules.minSide, rules.maxSide);
    }
    return resolveFit(plan, next);
  };
  const snap = contact(plan, p, edge, reach, half);
  if (snap) {
    const fit = resized(snap.target, true);
    if (fit.offers.some((l) => l.outlet === snap.outlet && l.gap! < 1e-6)) return fit;
  }
  return resized(reach, false);
}

function edit(plan: Plan, p: Placement, change: FitChange): Placement {
  if ("toggleHatch" in change) return toggleHatch(plan, p, change.toggleHatch);
  if ("point" in change) {
    if (!change.point.every(Number.isFinite)) return p;
    return change.edge === undefined ? move(plan, p, change.point) : stretch(plan, p, change.edge, change.point);
  }
  const { id, w, d, gap } = p.joint;
  if ("parent" in change) {
    const wall = passageWall(change.parent);
    const out = wall
      ? passageHatch(wall, stationAt(p.room.x))
      : fixedHatches(plan).find((h) => h.key === change.parent);
    return out ? atHatch(plan, id, { w: w!, d: d! }, out, p.room.turn!, gap, p.joint.closed) : p;
  }
  if ("rotate" in change) {
    const { closed, ...joint } = p.joint;
    const entry = inlet(id, p.out, p.room.turn! + 1);
    return resolveFit(plan, { ...joint, entry, ...openings(closed, entry) });
  }
  return resolveFit(plan, { ...p.joint, ...change });
}

// Re-evaluate the actual geometry before carrying over any selected pairs.
// Moving a room alone never opens an extra hatch on a different neighbour.
export function fitDock(plan: Plan, p: Placement, change: FitChange): Placement {
  const { connections, ...joint } = p.joint;
  const base = connections ? { ...p, joint } : p;
  const next = edit(plan, base, change);
  if (next === base) return p;
  if (!next.offers.length) return next;
  const edge = "toggleHatch" in change ? change.toggleHatch : "point" in change ? change.edge : undefined;
  const inlet = edge === undefined ? undefined : joint.id + "." + localWall(next, edge);
  const skipped = new Set<string>();
  for (const link of next.offers) {
    const keep = p.additional.some((l) => l.outlet === link.outlet && l.inlet === link.inlet);
    const selected = inlet === link.inlet && ("toggleHatch" in change || link.gap! < 1e-6);
    const closed = next.joint.closed?.some((wall) => link.inlet === joint.id + "." + wall);
    if (closed || !(keep || selected)) skipped.add(link.outlet);
  }
  return chooseConnections(next, skipped);
}
