import { type Plan } from "../plan";
import { spans } from "../docking";

export type Thruster = { x: number; y: number; z: number; radius: number };
export type Equipment = ReturnType<typeof layout>;

export const jetLength = (r: number) => 6.58 * r + 1.1;

// The room can approach from either side, far behind the actual socket.
// Reserve the full, flared exhaust volume AND the bell, not just its centre.
export function clearsHull(t: Thruster, occupied: ReturnType<typeof spans>) {
  const width = 1.43 * t.radius + 0.085;
  return occupied.every(
    ([left, low, right, high]) =>
      right <= t.x - jetLength(t.radius) - 0.05 || left >= t.x || high <= t.y - width || low >= t.y + width,
  );
}

// Only fixtures actually present on an active module can emit plasma.
// Coordinates are in the same XY deck plane as the baked engine throats.
export function layout(plan: Plan) {
  const ids = new Set(plan.base);
  const modules = plan.rooms.filter((r) => plan.ids.includes(r.id));
  // A rotated outboard cabin can use 10.1 as an ordinary side socket.
  // Retire only the physical engine bank attached to the occupied port.
  const occupied = new Set(plan.links.filter((l) => l.custom).flatMap((l) => [l.outlet, l.inlet]));
  const thrusters: Thruster[] = [];
  const blocked = new Set<number>();
  const boxes = spans(plan);
  function bank(id: number, ports: Thruster[]) {
    const owner = modules.find((m) => m.id === id)!;
    const plane = owner.x - owner.w * 0.5;
    const blockedBy = boxes.filter((b) => b[0] < plane - 0.02);
    if (
      ports.every(
        (t) =>
          clearsHull(t, blockedBy) &&
          blockedBy.every(
            ([x, lo, right, hi]) =>
              x >= plane || right <= t.x || lo >= t.y + t.radius + 0.16 || hi <= t.y - t.radius - 0.16,
          ),
      )
    )
      thrusters.push(...ports);
    else blocked.add(id);
  }
  const pair = (x: number, y: number, span: number, z: number, radius: number) =>
    [-1, 1].map((sign) => ({ x, y: y + sign * span, z, radius }));
  if (!occupied.has("1.0") && !ids.has(10)) bank(1, pair(-3.236, -2.3485, 1.167, 0.435, 0.494));
  if (!ids.has(3)) {
    if (!occupied.has("10.1") && ids.has(10))
      bank(
        10,
        [0, 1, 2].map((i) => ({ x: -10.179 - 0.061 * i, y: -0.408 - 1.619 * i, z: 0.901, radius: 0.574 })),
      );
    if (ids.has(17)) bank(17, pair(-8.514, 7.193, 0.7, 0.564, 0.463));
  } else if (!ids.has(9) && !plan.links.some((l) => l.custom && l.a === 3 && l.normal?.[0] === -1))
    bank(3, pair(-24.089, 1.92, 1.124, 0.429, 0.915));
  if (ids.has(9)) bank(9, pair(-32.646, 1.92, 1.164, 0.467, 1.091));
  if (ids.has(18)) bank(18, pair(-32.639, 7.56, 0.806, 0.482, 0.59));
  if (ids.has(19)) bank(19, pair(-32.639, -3.72, 0.806, 0.482, 0.59));
  const extension = !thrusters.length;
  if (extension) {
    const r = modules.reduce((a, b) => (a.x - a.w * 0.5 < b.x - b.w * 0.5 ? a : b));
    const dx = r.x - r.w * 0.5;
    thrusters.push(...pair(dx - 1.45, r.y, Math.min(0.94, r.d * 0.245), 0.43, 0.457));
  }
  const tail = Math.min(...modules.map((r) => r.x - r.w * 0.5), ...thrusters.map((t) => t.x));
  const bow = Math.max(...modules.map((r) => r.x + r.w * 0.5));
  const length = bow - tail;
  const low = Math.min(...modules.map((r) => r.y - r.d * 0.5)),
    high = Math.max(...modules.map((r) => r.y + r.d * 0.5));
  const centre = (low + high) * 0.5;
  // Only the power room has a recessed collector mount, one on its roof
  // and one underneath. It is never deployed while looking inside.
  const bay = modules.find((r) => r.id === 18);
  const mounts = bay
    ? [1, -1].map((sign) => ({ x: bay.x, y: bay.y, z: sign > 0 ? 2.852 : -0.875, sign }))
    : [];
  const panelWidth = 3.34,
    panelPitch = 1.08,
    panelCount = 3,
    unit = 0.66,
    boom = 0.84;
  const panelLength = panelPitch * panelCount;
  const maxSpan = (high - low) / 2 + 1.6;
  return {
    modules,
    blocked,
    extension,
    centre,
    tail,
    bow,
    length,
    thrusters,
    mounts,
    unit,
    boom,
    panelWidth,
    panelPitch,
    panelLength,
    panelCount,
    maxSpan,
  };
}

export function hinge(deployment: number) {
  return (1 - deployment) * (Math.PI * 0.5 - 0.099) + 0.074 * deployment;
}

// Project the occupied rooms and real solar booms. This is solely for camera
// framing. No mesh closes the voids between bays.
export function fit(
  h: Equipment,
  angle: number,
  elevation: number,
  aspect: number,
  deployment: number,
  mobile: boolean,
  wide: boolean,
) {
  const sx = Math.sin(angle),
    cz = Math.cos(angle),
    sa = Math.sin(elevation),
    ca = Math.cos(elevation);
  const range =
    Math.max(h.length, h.maxSpan * 1.2) *
    (2.62 - 1.32 * Math.pow(Math.max(0, -sx), 8) * (1 - Math.min(1, Math.abs(sa) * 1.61)));
  let minU = Infinity,
    maxU = -Infinity,
    minV = Infinity,
    maxV = -Infinity;
  const cx = (h.bow + h.tail) * 0.5;
  function point(x: number, Y: number, z: number) {
    const dx = x - cx,
      dz = z - 0.671,
      y = Y - h.centre;
    const u = dx * cz + y * sx,
      depth = dx * sx - y * cz;
    const v = dz * ca - depth * sa;
    const weight = range / (range - (depth * ca + dz * sa));
    const xPic = u * weight,
      yPic = v * weight;
    minU = Math.min(minU, xPic);
    maxU = Math.max(maxU, xPic);
    minV = Math.min(minV, yPic);
    maxV = Math.max(maxV, yPic);
  }
  for (const r of h.modules) {
    for (let i = -1; i <= 1; i += 2)
      for (let j = -1; j <= 1; j += 2) {
        const x = r.x + i * (r.w * 0.5),
          y = r.y + j * (i === 1 && r.id === 1 ? 0.937 : r.d * 0.5);
        point(x, y, -0.91);
        point(x, y, 2.87);
      }
  }
  if (!h.modules.some((r) => r.id === 2)) point(2.63, -5.67, -0.38);
  for (const e of h.thrusters) {
    for (const sign of [-1, 1]) {
      point(e.x, e.y + sign * e.radius, e.z + e.radius);
      point(e.x, e.y + sign * e.radius, e.z - e.radius);
    }
  }
  if (deployment > 0.002 && h.mounts.length) {
    const a = hinge(deployment);
    const offset = h.boom * (0.657 + 0.343 * deployment) + h.panelLength * Math.cos(a);
    for (const m of h.mounts)
      for (const sign of [-1, 1]) {
        const x = m.x + sign * h.panelWidth * 0.5;
        point(x, m.y, m.z + m.sign * offset);
        point(x, m.y + h.panelPitch * Math.sin(a), m.z + m.sign * offset);
      }
  }
  const widthPercent = mobile ? 0.918 : wide ? 0.594 : 0.812,
    heightPercent = mobile ? 0.475 : wide ? 0.598 : 0.679;
  const span = Math.max(
    (maxV - minV) / heightPercent,
    (maxU - minU) / (aspect * widthPercent),
    h.length * 0.227,
  );
  return { range, span, cx, offsetX: ((maxU + minU) * 0.5) / span, offsetY: (-(maxV + minV) * 0.5) / span };
}
