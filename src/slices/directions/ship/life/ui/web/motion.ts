import type { LifeItemKind } from "@contract";
import { length, type Routes, type Waypoint } from "./routes";
import type { Role } from "./rhythm";
import { clamp, ease, sleeping, turn, blend } from "./posture";

export type Foot = { x: number; z: number; lift: number; pitch: number; yaw: number; ground: number };
export type Motion = {
  id: string;
  slot: number;
  role: Role;
  site: string;
  x: number;
  z: number;
  floor: number;
  yaw: number;
  stride: number;
  walk: number;
  settled: number;
  room: number;
  task: string;
  working: boolean;
  meeting?: boolean;
  destination?: string;
  assigned?: boolean;
  desk?: boolean;
  onDuty?: boolean;
  meal?: boolean;
  feet?: readonly [Foot, Foot];
  gaze?: number;
  awake?: boolean;
  finishing?: boolean;
  /** Following the server's household life rather than the local timetable. */
  lifeDriven?: boolean;
  /** Kind of the real item visually held in a hand. */
  carry?: LifeItemKind;
  /** Standing at a surface with hands busy on it. */
  chore?: { kind: string; top: number; reach?: number; rim?: number };
};
export type PriorPose = Pick<Motion, "working" | "assigned" | "onDuty" | "meal" | "desk">;
export function before(s: Motion): PriorPose {
  return {
    working: s.working || !!s.finishing,
    assigned: s.assigned,
    desk: s.desk,
    onDuty: s.onDuty,
    meal: s.meal,
  };
}
export type Leg = {
  from: string;
  to: string;
  path: Waypoint[];
  distances: number[];
  len: number;
  elapsed: number;
  span: number;
  leave: number;
  arrive: number;
  initial: number;
  final: number;
  steps: number;
  before?: PriorPose;
};
export const seated = (site: string) =>
  ["tea", "cup", "cupEast", "cupWest", "cupSouth", "break", "mess0", "mess1", "mess2", "mess3"].includes(
    site,
  );
export const approach = (site: string) =>
  site.startsWith("spot")
    ? 0.19
    : site.startsWith("bench-12-") || site === "starterBunk"
      ? 4.52
      : sleeping(site)
        ? site.endsWith("Bed")
          ? 3.45
          : 3.04
        : site === "tech"
          ? 1.36
          : site.startsWith("bench-") ||
              site.startsWith("stool-") ||
              site === "helm" ||
              site.startsWith("council") ||
              seated(site)
            ? 1.68
            : 0.57;
export const duration = (leg: Leg) => leg.leave + leg.span + leg.arrive;

export function orientation(routes: Routes, n: Waypoint) {
  if (n.facing !== undefined) return n.facing;
  const site = n.id;
  const seat = routes.seats.get(site);
  const local =
    seat?.angle ??
    (sleeping(site)
      ? Math.PI
      : site === "study"
        ? -1.36
        : site === "backup"
          ? -1.94
          : site === "testBench"
            ? 2.97
            : site === "lookout"
              ? -Math.PI / 2
              : site === "books"
                ? 1.55
                : site === "pantry"
                  ? 0
                  : site.startsWith("room")
                    ? Math.PI / 2
                    : 0.24);
  return local + routes.frame(n.room).angle;
}
export function start(
  routes: Routes,
  origin: string,
  to: string,
  pace: number,
  path = routes.path(origin, to),
  yaw?: number,
): Leg | undefined {
  if (path.length < 2) return;
  const distances = [0];
  let len = 0;
  for (let i = 1; i < path.length; i++) {
    len += length(path[i - 1]!, path[i]!);
    distances.push(len);
  }
  const initial = yaw ?? orientation(routes, path[0]!);
  const destination = path.at(-1)!;
  const transition = (site: string) =>
    routes.seats.get(site)?.starter01 ? (site === "helm" ? 2.53 : 2.18) : approach(site);
  // Shorter steps for slower walkers. Divide the full path into an integer
  // number of steps so neither foot needs a correction at the destination.
  const lengthPerStep = blend(0.502, 0.564, clamp((pace - 1.11) / 0.155));
  const leg: Leg = {
    from: origin,
    to,
    path,
    distances,
    len,
    elapsed: 0,
    span: len / pace + 0.385,
    leave: transition(origin),
    arrive: transition(to),
    initial,
    final: orientation(routes, destination),
    steps: Math.max(1, Math.ceil(len / lengthPerStep)),
  };
  // A free floor point has no preferred direction. Use the same lookback
  // as the last walking frame, even if the clock skips straight to arrival.
  if (to.startsWith("spot") && destination.facing === undefined)
    leg.final = bearing(leg, len, bodyRadius);
  return leg;
}
const bodyRadius = 0.34;
export function distanceAt(l: Leg, t: number) {
  const span = l.span,
    r = Math.min(0.385, span * 0.326),
    q = clamp(t / span) * span;
  return (
    (l.len *
      (q < r ? (q * q) / (2 * r) : q > span - r ? span - r - (span - q) ** 2 / (2 * r) : q - r * 0.5)) /
    (span - r)
  );
}
function along(l: Leg, dist: number) {
  const d = Math.max(0, Math.min(l.len, dist));
  let i = 1;
  while (i < l.path.length - 1 && l.distances[i]! < d) i++;
  const a = l.path[i - 1]!,
    b = l.path[i]!;
  const k = clamp((d - l.distances[i - 1]!) / Math.max(1e-8, l.distances[i]! - l.distances[i - 1]!));
  return {
    x: blend(a.x, b.x, k),
    z: blend(a.z, b.z, k),
    floor: blend(a.floor, b.floor, k),
    room: k < 0.5 ? a.room : b.room,
  };
}
function bearing(l: Leg, d: number, radius = 0.25) {
  const a = along(l, d - radius),
    b = along(l, d + radius);
  return length(a, b) < 1e-5 ? l.initial : Math.atan2(a.z - b.z, b.x - a.x);
}
export function sample(l: Leg, elapsed: number) {
  const t = elapsed - l.leave;
  const d = distanceAt(l, t);
  const point = along(l, d);
  const settled = t < 0 ? ease(-t / l.leave) : ease((t - l.span) / l.arrive);
  const site = t >= l.span ? l.to : t < 0 ? l.from : "";
  return { ...point, settled, site, d, t };
}

// A foot is fixed to a location in the ship's frame for the stance half
// of its cycle, even on a turn or while decelerating. Only the free foot
// swings to the next foothold. Each walk starts and ends with both feet down.
function footfall(l: Leg, k: number, side: number, lift: number) {
  const d = (l.len * k) / l.steps;
  const end = 1 - ease(Math.min(k, l.steps - k), 0, 1);
  const a = along(l, d),
    yaw = bearing(l, d, blend(0.246, bodyRadius, end));
  const lateral = (0.093 + 0.019 * end + 0.032 * lift) * side,
    longitudinal = 0.065 * side * end;
  return {
    x: a.x + lateral * Math.sin(yaw) + longitudinal * Math.cos(yaw),
    z: a.z + lateral * Math.cos(yaw) - longitudinal * Math.sin(yaw),
    yaw,
    floor: a.floor,
  };
}
function footprint(l: Leg, state: Motion, side: number): Foot {
  const step = state.stride;
  const parity = side > 0 ? 1 : 0;
  const base = 2 * Math.floor((step - parity + 0.5) / 2) + parity;
  const left = Math.max(base + 0.5, 0),
    right = Math.min(base + 1.5, l.steps);
  const swing = right > left ? clamp((step - left) / (right - left)) : 0;
  // Lift before advancing and settle after landing. A foot that is still
  // touching the deck must not advance with the passing leg.
  const reach = ease(swing, 0.054, 0.946);
  const lift = Math.sin(Math.PI * swing) ** 1.46;
  // Sweep along the navigable centreline. A straight chord on a sharp
  // corner can go through a wall or the ankle of the supporting leg.
  const contact = footfall(
    l, blend(Math.max(0, base), Math.min(l.steps, base + 2), reach), side, Math.sin(Math.PI * reach),
  );
  const dx = contact.x - state.x,
    dz = contact.z - state.z;
  const c = Math.cos(state.yaw),
    s = Math.sin(state.yaw);
  const toe = left > 0 ? ease(step, left - 0.37, left) * (1 - ease(swing, 0, 0.341)) : 0;
  // Roll the leading boot down after contact. The stance branch must
  // continue the heel angle of the preceding swing across the phase seam.
  const heel = swing > 0
    ? ease(swing, 0.64, 0.91) * (1 - ease(step, l.steps - 0.55, l.steps))
    : base > 0 ? 1 - ease(step, base - 0.5, base - 0.26) : 0;
  const yaw = contact.yaw - state.yaw;
  return {
    x: c * dx - s * dz,
    z: s * dx + c * dz,
    ground: contact.floor - state.floor,
    lift: 0.045 * lift,
    pitch: -0.16 * toe - 0.345 * Math.sin(Math.PI * swing) * (1 - ease(swing, 0.31, 0.73)) + 0.145 * heel,
    yaw: Math.atan2(Math.sin(yaw), Math.cos(yaw)),
  };
}

// A direction change on the spot needs two small steps. Each stationary
// foot keeps the old bearing until the opposite foot has taken the load.
function pivot(side: number, from: number, to: number, phase: number, yaw: number): Foot {
  const angle = turn(from, to, 1) - from;
  const first = (angle > 0 ? -1 : 1) === side;
  const share = first ? ease(phase, 0.015, 0.49) : ease(phase, 0.51, 0.985);
  const rotation = from + angle * share - yaw;
  const c = Math.cos(rotation),
    s = Math.sin(rotation);
  return {
    x: side * (0.065 * c + 0.112 * s),
    z: side * (0.112 * c - 0.065 * s),
    yaw: rotation,
    pitch: 0,
    ground: 0,
    lift: 0.057 * Math.sin(share * Math.PI) * Math.min(1, Math.abs(angle)),
  };
}

export function step(l: Leg, s: Motion) {
  const { x, z, floor, room, t, d, site, settled } = sample(l, l.elapsed);
  const ramp = Math.min(0.385, l.span * 0.326);
  let yaw = bearing(l, d, bodyRadius);
  let pivoting: Motion["feet"];
  // Seats and berths pivot the body locally. Keep the same standing foot
  // orientation for the duration of that pivot.
  if (
    !sleeping(site) &&
    !seated(site) &&
    !site.startsWith("council") &&
    !site.startsWith("stool-") &&
    !site.startsWith("bench-") &&
    site !== "helm"
  ) {
    if (t < 0 || t > l.span) {
      const from = t < 0 ? l.initial : yaw,
        to = t < 0 ? yaw : l.final;
      const k = t < 0 ? 1 - settled : settled;
      yaw = turn(from, to, k);
      if (k > 0 && k < 1 && Math.abs(turn(from, to, 1) - from) > 0.075)
        pivoting = [pivot(-1, from, to, k, yaw), pivot(1, from, to, k, yaw)];
    }
  }
  s.x = x;
  s.z = z;
  s.floor = floor;
  s.room = room;
  s.yaw = yaw;
  s.settled = settled;
  s.walk = l.len < 0.02 ? 0 : ease(t / ramp) * ease((l.span - t) / ramp);
  s.stride = l.len < 0.02 ? 0 : (d * l.steps) / l.len;
  s.feet = s.walk > 0 ? [footprint(l, s, -1), footprint(l, s, 1)] : pivoting;
  const ahead = bearing(l, Math.min(d + 0.297, l.len), 0.316);
  const aim = turn(ahead, l.final, ease(d, l.len - 0.48, l.len));
  s.gaze = s.walk * Math.max(-0.67, Math.min(0.67, turn(yaw, aim, 0.495) - yaw));
  s.site = site;
  s.destination = l.to;
}
