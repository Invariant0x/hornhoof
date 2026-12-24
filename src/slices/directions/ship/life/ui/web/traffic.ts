import { before, duration, sample, start, step, type Leg, type Motion } from "./motion";
import { chairPose, bedPose, sleeping } from "./posture";
import type { Point } from "./placement";
import { matIds } from "./seats";
import { length, type Routes } from "./routes";

// A stride may cross several navigation points in the same narrow doorway.
// Reserve the physical trajectory, not just the names of those points.
const clearance = 0.515;
const spacing = 0.07;
const sq = clearance ** 2;
type Body = Point & { level: number };
type Position = Point & { site: string; room: number; settled: number };
type Walker = {
  site: string;
  target: string;
  state: Motion;
  pace: number;
  leg?: Leg;
  retryAt?: number;
  yieldFor?: string;
};
type Trace = { samples: Body[]; end: number };
function occupiedMats(crew: Walker[], except: Walker) {
  return matIds.reduce(
    (mask, id, i) =>
      crew.some((q) => q !== except && (q.site === id || q.target === id)) ? mask | (1 << i) : mask,
    0,
  );
}
export function bodyAt(routes: Routes, pose: Position): Body {
  const { x, z, site, room, settled } = pose;
  const seat = routes.seats.get(site);
  if (!seat && !sleeping(site)) return { x, z, level: 0 };
  const frame = routes.frame(room),
    from = frame.local(x, z);
  if (seat) {
    const point = chairPose(from, seat, settled);
    return { ...frame.deck(point.x, point.z), level: 0 };
  }
  const rest = bedPose(from, site as Parameters<typeof bedPose>[1], settled);
  const level = rest.slide > 0.1 ? (rest.upper ? 2 : 1) : 0;
  return { ...frame.deck(rest.x, rest.z), level };
}

function intersects(a: Body, b: Body, minimum = sq) {
  if (a.level && b.level && a.level !== b.level) return false;
  return (a.x - b.x) ** 2 + (a.z - b.z) ** 2 < minimum;
}

function position(trace: Trace, t: number, point: Body) {
  const index = Math.min(trace.samples.length - 1, Math.max(0, t / spacing));
  const i = Math.floor(index);
  const a = trace.samples[i]!,
    b = trace.samples[i + 1] ?? a;
  point.x = a.x + (b.x - a.x) * (index - i);
  point.z = a.z + (b.z - a.z) * (index - i);
  point.level = a.level === b.level ? a.level : 0;
  return point;
}

export class Traffic {
  private readonly cache = new WeakMap<Leg, Trace>();
  constructor(private routes: Routes) {}
  private trace(leg: Leg) {
    const saved = this.cache.get(leg);
    if (saved) return saved;
    const end = duration(leg),
      samples: Body[] = [];
    for (let i = 0; i <= Math.ceil(end / spacing); i++) {
      samples.push(bodyAt(this.routes, sample(leg, i * spacing)));
    }
    const trace = { end, samples };
    this.cache.set(leg, trace);
    return trace;
  }

  private movingConflict(leg: Leg, other: Leg, delay: number) {
    const a = this.trace(leg),
      b = this.trace(other);
    const end = Math.max(a.end + delay, b.end - other.elapsed);
    const p = { x: 0, z: 0, level: 0 },
      q = { x: 0, z: 0, level: 0 };
    let lastX = 0,
      lastZ = 0,
      previous = false;
    for (let i = 0; i <= Math.ceil(end / spacing); i++) {
      const t = i * spacing;
      position(a, t - delay, p);
      position(b, t + other.elapsed, q);
      if (p.level && q.level && p.level !== q.level) {
        previous = false;
        continue;
      }
      // Closest approach of the two moving centres within this interval.
      // Sampling only at the ends misses a glancing shoulder collision.
      const x = p.x - q.x,
        z = p.z - q.z,
        dx = x - lastX,
        dz = z - lastZ;
      const nearest = previous
        ? Math.max(0, Math.min(1, -(lastX * dx + lastZ * dz) / (dx * dx + dz * dz || 1)))
        : 1;
      if ((lastX + dx * nearest) ** 2 + (lastZ + dz * nearest) ** 2 < sq) return true;
      lastX = x;
      lastZ = z;
      previous = true;
    }
    return false;
  }

  canAppear(p: Walker, site: Point & { id: string; room: number }, crew: Walker[]) {
    const position = bodyAt(this.routes, { ...site, site: site.id, settled: 1 });
    return !crew.some((q) => q !== p && intersects(position, bodyAt(this.routes, q.state)));
  }

  canStop(p: Walker, crew: Walker[]) {
    const where = bodyAt(this.routes, p.state);
    return !crew.some((q) => {
      if (q === p || !q.leg) return false;
      const trace = this.trace(q.leg);
      for (
        let i = Math.max(0, Math.floor(q.leg.elapsed / spacing));
        i < trace.samples.length;
        i++
      ) {
        if (intersects(where, trace.samples[i]!)) return true;
      }
      return false;
    });
  }

  private attempt(p: Walker, goal: string, crew: Walker[], now: number, allowYield: boolean) {
    const occupied = occupiedMats(crew, p);
    const route = this.routes.walkPath(this.routes.path(p.site, goal), occupied);
    const plan = (path = route) => start(this.routes, p.site, goal, p.pace, path, p.state.yaw);
    let leg = plan();
    if (!leg) return false;
    const others = crew.filter((q) => q !== p);
    const stationary = others
      .filter((q) => !q.leg)
      .map((q) => ({ q, pos: bodyAt(this.routes, q.state) }));
    const moving = others.filter((q) => q.leg);
    const conflict = (trip: Leg) => {
      const track = this.trace(trip);
      return stationary.find((q) => track.samples.some((a) => intersects(a, q.pos)));
    };
    let blocker = conflict(leg);
    if (blocker) {
      const side = plan(
        this.routes.bypass(
          route,
          stationary.map((q) => q.pos),
          clearance + 0.061,
          occupied,
        ),
      );
      if (side) {
        const obstacle = conflict(side);
        if (!obstacle) {
          blocker = undefined;
          leg = side;
        }
      }
    }
    if (blocker) {
      if (allowYield) this.makeWay(blocker.q, p, leg, crew, now);
      return false;
    }
    // A crossing starts when there is enough time for the whole party to
    // clear it. A queued character keeps the old pose until the first step.
    for (let delay = 0; delay <= (sleeping(p.site) ? 6 : 2.5); delay += 0.25) {
      if (moving.some((q) => this.movingConflict(leg!, q.leg!, delay))) continue;
      leg.before = before(p.state);
      p.leg = leg;
      leg.elapsed = -delay;
      step(leg, p.state);
      return true;
    }
    return false;
  }

  private makeWay(q: Walker, p: Walker, trip: Leg, crew: Walker[], now: number) {
    if (q.leg || q.yieldFor || sleeping(q.site)) return;
    const at = bodyAt(this.routes, q.state);
    const trace = this.trace(trip);
    const occupied = crew.filter((r) => r !== q).map((r) => bodyAt(this.routes, r.state));
    const allowed = (point: Point) => {
      if (occupied.some((a) => length(a, point) < 0.69)) return false;
      return !trace.samples.some((a) => (point.x - a.x) ** 2 + (point.z - a.z) ** 2 < 0.69 ** 2);
    };
    // Step into the closest pocket of clear floor. The original instruction
    // remains intact and will be resumed as soon as the passage is free.
    const deployed = occupiedMats(crew, q);
    for (const [dx, dz] of [
      [0, 0],
      [0.84, 0],
      [-0.84, 0],
      [0, 0.84],
      [0, -0.84],
    ] as const) {
      const aside = this.routes.closest(at.x + dx, at.z + dz, allowed, deployed);
      if (!aside) continue;
      if (this.attempt(q, aside, crew, now, false)) {
        q.yieldFor = p.state.id;
        q.retryAt = now + duration(q.leg!) + 0.65;
        return;
      }
      this.routes.discard(aside);
    }
  }

  private depth(id: string) {
    const seat = this.routes.seats.get(id);
    return seat?.slide ? length(seat, seat.slide) : 0;
  }
  release(crew: Walker[], now: number) {
    // Fill a wall bench from the middle outwards; vacate it from the ends.
    // Crew arriving from different rooms can walk at the same time.
    const queued = crew.filter(
      (p) => !p.leg && p.site !== p.target && now >= (p.retryAt ?? 0) - 1e-7,
    );
    queued.sort(
      (a, b) =>
        this.depth(b.target) - this.depth(a.target) || this.depth(a.site) - this.depth(b.site),
    );
    for (const p of queued) this.depart(p, crew, now);
  }
  private depart(p: Walker, crew: Walker[], now: number) {
    if (p.leg || p.site === p.target || now < (p.retryAt ?? 0) - 1e-7) return;
    const chair = this.routes.seats.get(p.target);
    if (
      chair?.slide &&
      !p.yieldFor &&
      crew.some((q) => {
        const other = this.routes.seats.get(q.target);
        return (
          p !== q &&
          other?.slide?.x === chair.slide!.x &&
          this.depth(q.target) > this.depth(p.target) &&
          q.site !== q.target &&
          !q.yieldFor &&
          !q.leg
        );
      })
    ) {
      p.retryAt = now + 0.33;
      return;
    }
    if (p.yieldFor) {
      const pass = crew.find((q) => q.state.id === p.yieldFor);
      if (pass && !pass.leg && pass.site !== pass.target && now < (p.retryAt ?? 0) + 2) {
        return;
      }
      p.yieldFor = undefined;
    }
    const ok = this.attempt(p, p.target, crew, now, true);
    p.retryAt = ok ? 0 : now + 0.32;
  }
}
