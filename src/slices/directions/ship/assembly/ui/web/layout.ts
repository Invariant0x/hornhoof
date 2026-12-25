import { V, at, between, offset, type Vec } from "./draw";
import { clamp } from "./phase";
import type { Bridge } from "./passage";

export type Site = Pick<Bridge, "fromHalf" | "toHalf"> & {
  room: { id: number; x: number; y: number; w: number; d: number; turn?: number };
  custom?: true;
  additional?: readonly Bridge[];
  invalid?: boolean;
  from: readonly [number, number];
  to: readonly [number, number];
  progress: number | null;
  reduced: boolean;
};

const point = (x: number, z: number) => new V(x, 0, z);

// These are the corners of the actual deck, in metres relative to its centre.
// The command hall has broad chamfers, the lounge a narrow bow.
function perimeter({ id, w, d }: Site["room"]) {
  const a = w / 2,
    b = d / 2;
  const cut = Math.min(a * 0.48, b * 0.48, id === 3 ? 1.9 : id === 24 ? 0.24 : 0.44);
  const front = id === 26 ? 0.32 : cut;
  const back = id === 10 ? 0.91 : id === 13 ? 0.72 : id === 17 ? 0.65 : front;
  const east = id === 13 ? 0.79 : front;
  const points = [point(-a + back, -b)];
  if (id === 26) {
    points.push(point(1.39, -b), point(a, -1.58), point(a, 1.58), point(1.39, b));
  } else {
    if (id === 10) points.push(point(a, -b));
    else points.push(point(a - east, -b), point(a, -b + east));
    if (id === 17) points.push(point(a, b));
    else points.push(point(a, b - east), point(a - east, b));
  }
  if (id === 13) points.push(point(-a, b));
  else points.push(point(-a + back, b), point(-a, b - back));
  points.push(point(-a, -b + back));
  return points;
}

function path(points: Vec[]) {
  let length = 0;
  const spans = points
    .slice(1)
    .map((b, i) => {
      const a = points[i]!;
      const start = length;
      const span = a.distanceTo(b);
      length += span;
      return { a, b, start, span };
    })
    .filter((e) => e.span > 0.00001);
  function sample(distance: number) {
    if (!spans.length) return points[0]!.clone();
    const t = ((distance % length) + length) % length;
    const { a, b, start, span } = spans.find((e) => t < e.start + e.span) ?? spans[0]!;
    return between(a, b, clamp((t - start) / span));
  }
  return { spans, length, sample };
}

// A transverse section of a convex footprint. Recessed end plates fit even
// the clipped corners without projecting beyond the walls.
function sectionalFloor(outline: Vec[], normal: Vec) {
  const along = normal.clone().negate(),
    across = point(-along.z, along.x);
  const distances = outline.map((v) => v.dot(along));
  const start = Math.min(...distances),
    length = Math.max(...distances) - start;
  const count = Math.ceil(length / 0.68),
    step = length / count;
  function limits(pos: number) {
    const cuts: number[] = [];
    for (let i = 0; i < outline.length; i++) {
      const a = outline[i]!,
        b = outline[(i + 1) % outline.length]!;
      const s = a.dot(along),
        t = b.dot(along);
      if (Math.abs(t - s) < 1e-6 || pos < Math.min(s, t) || pos > Math.max(s, t)) continue;
      cuts.push(between(a, b, (pos - s) / (t - s)).dot(across));
    }
    return [Math.min(...cuts), Math.max(...cuts)] as const;
  }
  return Array.from({ length: count }, (_, i) => {
    const pos = start + step * (i + 0.5);
    const [left, right] = limits(pos - step * 0.48);
    const [nextLeft, nextRight] = limits(pos + step * 0.48);
    const center = along.clone().multiplyScalar(pos);
    const a = offset(center, across, Math.max(left, nextLeft) + 0.04);
    const b = offset(center, across, Math.min(right, nextRight) - 0.04);
    return { a, b, step, fraction: i / count };
  });
}

export function layout(site: Site) {
  // Port coordinates and dimensions already include the placement rotation.
  // Undo it here, then rotate the finished site once about its own centre.
  const { room } = site;
  const turn = (room.turn ?? 0) & 3;
  const local = (xy: Site["from"]) => {
    const x = xy[0] - room.x,
      y = xy[1] - room.y;
    if (turn === 1) return point(y, x);
    if (turn === 2) return point(-x, y);
    if (turn === 3) return point(-y, -x);
    return point(x, -y);
  };
  const size = turn % 2 ? { ...room, w: room.d, d: room.w } : room;
  const a = size.w / 2,
    b = size.d / 2;
  const hatch = (v: Vec, n: Vec) => {
    const side = point(-n.z, n.x);
    const p = (x: number, h: number) => at(offset(v, side, x), h);
    return path([
      p(-0.73, 0.02),
      p(-0.81, 0.16),
      p(-0.81, 1.89),
      p(-0.58, 2.15),
      p(0.58, 2.15),
      p(0.81, 1.89),
      p(0.81, 0.16),
      p(0.73, 0.02),
      p(-0.73, 0.02),
    ]);
  };
  function entrance(from: Site["from"], to: Site["to"], custom: boolean) {
    const oldPort = local(from),
      port = local(to);
    const xFace =
      custom && oldPort.distanceToSquared(port) > 0.0004
        ? Math.abs(oldPort.x - port.x) > Math.abs(oldPort.z - port.z)
        : Math.abs(port.x / a) >= Math.abs(port.z / b);
    const route = [oldPort];
    if (oldPort.distanceToSquared(port) > 0.00001) route.push(port);

    // The machine bay is offset from its T-junction. Its zero-length built-in
    // port turns once before reaching the wall. The other sockets are straight.
    const bend = !custom && room.id === 17 && Math.abs(port.x) > a && port.z > b;
    if (bend) route.push(point(port.x, b - 0.87));
    const end = route[route.length - 1]!;
    const normal = xFace || bend ? point(Math.sign(end.x), 0) : point(0, Math.sign(end.z));
    const join = normal.x ? point(normal.x * a, end.z) : point(end.x, normal.z * b);
    if (!custom && end.distanceToSquared(join) > 0.00001) route.push(join);
    const oldFace = route.length > 1 ? new V().subVectors(oldPort, route[1]!).normalize() : normal;
    // Use one deck plate around the short 90° bend. Its lateral opening
    // faces the bay instead of growing a railing across the new passage.
    const tip = bend ? offset(end, oldFace, -0.741) : custom ? port : join;
    const link = path([oldPort, tip]);
    const side = point(-oldFace.z, oldFace.x);
    const half = bend ? join.distanceTo(end) : 0.792;
    const rails =
      link.length < 0.004
        ? []
        : [half, -half].map((s) => ({
            a: offset(oldPort, side, s),
            b: offset(tip, side, s),
          }));
    if (bend) {
      const inner = rails[0]!,
        outer = rails[1]!;
      inner.b = offset(join, oldFace, 0.741);
      rails.push({ a: outer.b, b: offset(join, oldFace, -0.741) });
    }
    return { oldPort, oldFace, join, normal, link, rails, half, custom, gate: hatch(oldPort, oldFace) };
  }
  const primary = entrance(site.from, site.to, !!site.custom);
  const { join, normal } = primary;
  const connections = site.additional ?? [];
  const doors = [primary, ...connections.map((b) => entrance(b.from, b.to, true))];
  const bridges: Bridge[] = [];
  if (site.custom || primary.oldPort.distanceToSquared(local(site.to)) > 0.00001) {
    const outside = primary.oldFace.clone().applyAxisAngle(new V(0, 1, 0), (turn * Math.PI) / 2);
    bridges.push({ from: site.from, to: site.to, normal: [-outside.x, outside.z], fromHalf: site.fromHalf, toHalf: site.toHalf });
  }
  bridges.push(...connections);
  const outline = perimeter(size);
  const entry = outline.findIndex((p, index) => {
    const q = outline[(index + 1) % outline.length]!;
    return Math.abs(p.distanceTo(q) - (p.distanceTo(join) + q.distanceTo(join))) < 0.001;
  });
  const corners = [...outline.slice(entry + 1), ...outline.slice(0, entry + 1)];
  const rim = path([join, ...corners, join]);

  const depth = Math.max(...outline.map((v) => join.dot(normal) - v.dot(normal)));
  const distance = (point: Vec) => clamp((join.dot(normal) - point.dot(normal)) / depth);

  // Cut every new aperture from the same continuous perimeter. The
  // upper seam stays intact above each opening; no strut crosses a door.
  const cuts = [0, rim.length];
  for (const door of doors.slice(1)) {
    const edge = rim.spans.find(
      ({ a, b, span }) => a.distanceTo(door.join) + b.distanceTo(door.join) - span < 0.001,
    );
    if (edge) cuts.push(edge.start + edge.a.distanceTo(door.join));
  }
  cuts.sort((a, b) => a - b);
  const girders = rim.spans.flatMap(({ a, b, span, start }) => {
    const tangent = new V().subVectors(b, a).normalize();
    const outward = point(tangent.z, -tangent.x);
    return cuts.slice(1).flatMap((to, i) => {
      const head = Math.max(0, cuts[i]! + 0.748 - start);
      const tail = Math.min(span, to - start - 0.748);
      if (tail - head < 0.018) return [];
      const count = Math.ceil((tail - head) / 1.48);
      const step = (tail - head) / count;
      return Array.from({ length: count }, (_, j) => {
        const s = head + j * step;
        const left = offset(a, tangent, s),
          right = offset(a, tangent, s + step);
        return {
          a: left,
          b: right,
          near: distance(left),
          far: distance(right),
          outward,
          fraction: (start + s) / rim.length,
        };
      });
    });
  });

  return {
    ...primary,
    doors,
    bridges,
    rim,
    girders,
    corners,
    depth,
    turn,
    width: size.w,
    length: size.d,
    floor: sectionalFloor(outline, normal),
  };
}

export type Layout = ReturnType<typeof layout>;
export type Entrance = Layout["doors"][number];

/** The building site shown for a placement being previewed or built. */
export function siteFor(
  placement:
    | {
        room: Site["room"];
        link: { start: Site["from"]; end: Site["to"] };
        additional: readonly { start: Site["from"]; end: Site["to"]; normal: Bridge["normal"] }[];
        issue?: unknown;
      }
    | undefined,
  progress: number | null,
  reduced: boolean,
): Site | null {
  return placement
    ? {
        room: placement.room,
        from: placement.link.start,
        to: placement.link.end,
        additional: placement.additional.map((l) => ({ from: l.start, to: l.end, normal: l.normal })),
        progress,
        reduced,
        custom: true,
        invalid: !!placement.issue,
      }
    : null;
}
