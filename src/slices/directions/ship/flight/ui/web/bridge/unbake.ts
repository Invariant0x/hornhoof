import * as T from "three";
import { erasers, liveErasers, type Eraser } from "./erase";

/**
 * The atlas has a dark contact shadow baked in under every prop. Once the prop is
 * erased the shadow shows as a black spot, so it is painted out at load: the
 * same patch of surface, taken from a clean spot beside it, is stamped over it.
 */
export type Job = {
  zone: Eraser;
  /** Atlas uv of the zone's centre. */
  cu: number;
  cv: number;
  /** uv per metre over Blender x and y: du/dx, du/dy, dv/dx, dv/dy. */
  j: [number, number, number, number];
  /** Atlas rectangles (uv) of the tabletop faces the shadow touches; elsewhere the atlas is unused padding. */
  islands?: [number, number, number, number][];
  /** Atlas rectangles (uv) of a coaster under the prop: its baked-over middle gets the colour of its rim. */
  pads?: [number, number, number, number][];
  /** Other props of the same room, whose shadows a source must keep away from. */
  rivals: Eraser[];
};
/** The tabletop is the largest upward face between these heights around a zone's floor. */
const BELOW = 0.012;
const ABOVE = 0.012;
const FLAT = 0.001;
const REACH = 0.8;

type Cand = {
  y: number;
  area: number;
  inside: boolean;
  gap: number;
  cu: number;
  cv: number;
  j: Job["j"];
  box: [number, number, number, number];
  /** Distance of the face centre from the zone, metres. */
  dist: number;
};

function gapToTriangle(
  px: number,
  py: number,
  p: number[][],
): { inside: boolean; gap: number } {
  const [a, b, c] = p as [number[], number[], number[]];
  const sign = (u: number[], v: number[]) =>
    (px - v[0]!) * (u[1]! - v[1]!) - (u[0]! - v[0]!) * (py - v[1]!);
  const d1 = sign(a, b),
    d2 = sign(b, c),
    d3 = sign(c, a);
  if (!((d1 < 0 || d2 < 0 || d3 < 0) && (d1 > 0 || d2 > 0 || d3 > 0)))
    return { inside: true, gap: 0 };
  let gap = Infinity;
  for (const [u, v] of [
    [a, b],
    [b, c],
    [c, a],
  ] as [number[], number[]][]) {
    const ex = v[0]! - u[0]!,
      ey = v[1]! - u[1]!;
    const t = Math.max(
      0,
      Math.min(
        1,
        ((px - u[0]!) * ex + (py - u[1]!) * ey) / (ex * ex + ey * ey || 1),
      ),
    );
    gap = Math.min(
      gap,
      Math.hypot(px - (u[0]! + t * ex), py - (u[1]! + t * ey)),
    );
  }
  return { inside: false, gap };
}

/** The mapping from the tabletop under every live zone of this mesh into its atlas. */
export function unbakeJobs(
  geometry: T.BufferGeometry,
  matrix: T.Matrix4,
  all: readonly Eraser[] = erasers,
): Job[] {
  const zones = liveErasers(all).filter((zone) => zone.shadow);
  const index = geometry.getIndex();
  const position = geometry.getAttribute("position");
  const color = geometry.getAttribute("color");
  const uv = geometry.getAttribute("uv");
  if (!index || !position || !color || !uv || !zones.length) return [];
  const rooms = new Set(zones.map((zone) => zone.room));
  const found = zones.map(() => [] as Cand[]);
  const a = [new T.Vector3(), new T.Vector3(), new T.Vector3()];
  const edge = new T.Vector3(),
    other = new T.Vector3();
  const src = index.array;
  for (let n = 0; n < src.length; n += 3) {
    const owner = Math.round(255 * color.getX(src[n]!));
    if (!rooms.has(owner)) continue;
    for (let k = 0; k < 3; k++)
      a[k]!.fromBufferAttribute(position, src[n + k]!).applyMatrix4(matrix);
    const y = (a[0]!.y + a[1]!.y + a[2]!.y) / 3;
    if (a.some((p) => Math.abs(p.y - y) > FLAT)) continue;
    edge.subVectors(a[1]!, a[0]!);
    other.subVectors(a[2]!, a[0]!);
    if (edge.cross(other).normalize().y < 0.9) continue;
    const plan = a.map((p) => [p.x, -p.z]);
    const [x0, y0] = plan[0]!;
    const d =
      (plan[1]![0]! - x0!) * (plan[2]![1]! - y0!) -
      (plan[2]![0]! - x0!) * (plan[1]![1]! - y0!);
    if (Math.abs(d) < 1.6e-3) continue;
    const at = (k: number, c: "x" | "y") =>
      c === "x" ? uv.getX(src[n + k]!) : uv.getY(src[n + k]!);
    const grad = (c: "x" | "y"): [number, number] => {
      const du1 = at(1, c) - at(0, c),
        du2 = at(2, c) - at(0, c);
      return [
        (du1 * (plan[2]![1]! - y0!) - du2 * (plan[1]![1]! - y0!)) / d,
        ((plan[1]![0]! - x0!) * du2 - (plan[2]![0]! - x0!) * du1) / d,
      ];
    };
    const [dudx, dudy] = grad("x");
    const [dvdx, dvdy] = grad("y");
    zones.forEach((zone, i) => {
      if (zone.room !== owner || y < zone.z0 - BELOW || y > zone.z0 + ABOVE)
        return;
      const { inside, gap } = gapToTriangle(zone.x, zone.y, plan);
      if (gap > REACH) return;
      const rx = zone.x - x0!,
        ry = zone.y - y0!;
      found[i]!.push({
        y,
        area: Math.abs(d) / 2,
        inside,
        gap,
        cu: at(0, "x") + dudx * rx + dudy * ry,
        cv: at(0, "y") + dvdx * rx + dvdy * ry,
        j: [dudx, dudy, dvdx, dvdy],
        dist: Math.hypot(
          (plan[0]![0]! + plan[1]![0]! + plan[2]![0]!) / 3 - zone.x,
          (plan[0]![1]! + plan[1]![1]! + plan[2]![1]!) / 3 - zone.y,
        ),
        box: [
          Math.min(at(0, "x"), at(1, "x"), at(2, "x")),
          Math.min(at(0, "y"), at(1, "y"), at(2, "y")),
          Math.max(at(0, "x"), at(1, "x"), at(2, "x")),
          Math.max(at(0, "y"), at(1, "y"), at(2, "y")),
        ],
      });
    });
  }
  const jobs: Job[] = [];
  zones.forEach((zone, i) => {
    const list = found[i]!;
    if (!list.length) return;
    // The tabletop is the biggest face; the coaster or the mug's own base sits just above it.
    const top = list.reduce((best, c) => (c.area > best.area ? c : best)).y;
    const pick = list
      .filter((c) => Math.abs(c.y - top) < 0.002 && c.area >= 0.0008)
      .sort(
        (p, q) =>
          Number(!p.inside) - Number(!q.inside) ||
          p.gap - q.gap ||
          q.area - p.area,
      )[0];
    if (!pick) return;
    // The shadow may spill over onto the neighbouring planks: paint wherever a tabletop face is mapped.
    const reachM = (zone.shadow ?? zone.r) + FEATHER + 0.01;
    const islands = list
      .filter(
        (c) =>
          Math.abs(c.y - top) < 0.002 &&
          c.area >= 0.0008 &&
          (c.gap <= reachM ||
            Math.hypot(c.cu - pick.cu, c.cv - pick.cv) < 2e-4),
      )
      .map((c) => c.box);
    const pads = list
      .filter(
        (c) =>
          c.y - top >= 0.002 && c.y - top <= 0.012 && c.dist <= zone.r + 0.02,
      )
      .map((c) => c.box);
    jobs.push({
      zone,
      cu: pick.cu,
      cv: pick.cv,
      j: pick.j,
      islands,
      pads: pads.length ? pads : undefined,
      rivals: erasers.filter(
        (e) => e !== zone && e.room === zone.room && !e.pending,
      ),
    });
  });
  return jobs;
}

export type Pixels = {
  data: Uint8ClampedArray;
  width: number;
  height: number;
  x0: number;
  y0: number;
};
const FEATHER = 0.015;
const DARK = 24;
const SHIFTS = [0.15, 0.18, 0.21, 0.24, 0.28, 0.32, 0.36, 0.42, 0.5, 0.6, 0.72];
const DIRECTIONS: [number, number][] = [
  [1, 0],
  [-1, 0],
  [0, 1],
  [0, -1],
  [Math.SQRT1_2, Math.SQRT1_2],
  [-Math.SQRT1_2, Math.SQRT1_2],
  [Math.SQRT1_2, -Math.SQRT1_2],
  [-Math.SQRT1_2, -Math.SQRT1_2],
];
const farthest = Math.max(...SHIFTS) + 0.2;

/** Atlas pixel mapping of a job: pixels per metre over Blender x and y. */
const grid = (job: Job, w: number, h: number) =>
  [job.j[0] * w, job.j[1] * w, job.j[2] * h, job.j[3] * h] as [
    number,
    number,
    number,
    number,
  ];

/** The atlas rectangle a job reads and writes: its zone plus every place a source may come from. */
export function reach(job: Job, w: number, h: number) {
  const [a, b, c, d] = grid(job, w, h);
  const metres = farthest + (job.zone.shadow ?? 0) + FEATHER;
  const rx = (Math.abs(a) + Math.abs(b)) * metres + 3;
  const ry = (Math.abs(c) + Math.abs(d)) * metres + 3;
  const x0 = Math.max(0, Math.floor(job.cu * w - rx));
  const y0 = Math.max(0, Math.floor(job.cv * h - ry));
  return {
    x: x0,
    y: y0,
    w: Math.min(w, Math.ceil(job.cu * w + rx)) - x0,
    h: Math.min(h, Math.ceil(job.cv * h + ry)) - y0,
  };
}

/** A coaster's middle was baked black under the prop: it takes the mean colour of the rest of the coaster. */
export function fillPad(
  px: Pixels,
  atlas: { width: number; height: number },
  box: readonly number[],
): boolean {
  const { data, width, height, x0, y0 } = px;
  const xa = Math.max(0, Math.floor(box[0]! * atlas.width) - x0),
    xb = Math.min(width, Math.ceil(box[2]! * atlas.width) - x0);
  const ya = Math.max(0, Math.floor(box[1]! * atlas.height) - y0),
    yb = Math.min(height, Math.ceil(box[3]! * atlas.height) - y0);
  const rim = [0, 0, 0];
  let n = 0;
  const dark: number[] = [];
  for (let j = ya; j < yb; j++)
    for (let i = xa; i < xb; i++) {
      const o = (j * width + i) * 4;
      if (
        0.299 * data[o]! + 0.587 * data[o + 1]! + 0.114 * data[o + 2]! >
        3 * DARK
      ) {
        for (let k = 0; k < 3; k++) rim[k]! += data[o + k]!;
        n++;
      } else dark.push(o);
    }
  if (!n || !dark.length) return false;
  for (const o of dark) for (let k = 0; k < 3; k++) data[o + k] = rim[k]! / n;
  return true;
}

/** Paints the baked shadow of one job out of the pixels. Returns false when nothing was painted. */
export function stampJob(
  px: Pixels,
  atlas: { width: number; height: number },
  job: Job,
): boolean {
  return stampShadow(px, atlas, job);
}

function stampShadow(
  px: Pixels,
  atlas: { width: number; height: number },
  job: Job,
): boolean {
  const { data, width, height, x0, y0 } = px;
  const [a, b, c, d] = grid(job, atlas.width, atlas.height);
  const det = a * d - b * c;
  if (Math.abs(det) < 1e-9) return false;
  const cx = job.cu * atlas.width - x0,
    cy = job.cv * atlas.height - y0;
  const r = job.zone.shadow ?? job.zone.r;
  const lum = (i: number) =>
    0.299 * data[i]! + 0.587 * data[i + 1]! + 0.114 * data[i + 2]!;
  const at = (fx: number, fy: number, k: number) => {
    const gx = Math.max(0, Math.min(width - 1.001, fx - 0.5)),
      gy = Math.max(0, Math.min(height - 1.001, fy - 0.5));
    const ix = Math.floor(gx),
      iy = Math.floor(gy);
    const tx = gx - ix,
      ty = gy - iy;
    const p = (iy * width + ix) * 4 + k;
    return (
      data[p]! * (1 - tx) * (1 - ty) +
      data[p + 4]! * tx * (1 - ty) +
      data[p + width * 4]! * (1 - tx) * ty +
      data[p + width * 4 + 4]! * tx * ty
    );
  };
  const inWindow = (fx: number, fy: number) =>
    fx >= 1 && fy >= 1 && fx < width - 1 && fy < height - 1;
  const islands = job.islands;
  // Padding around the islands holds no surface: whatever sits there is none of our business.
  const used = (fx: number, fy: number) =>
    !islands ||
    islands.some(
      (box) =>
        (x0 + fx) / atlas.width >= box[0] - 1e-4 &&
        (y0 + fy) / atlas.height >= box[1] - 1e-4 &&
        (x0 + fx) / atlas.width <= box[2] + 1e-4 &&
        (y0 + fy) / atlas.height <= box[3] + 1e-4,
    );
  // Probe points over the disc and just beyond its edge.
  const probe: [number, number][] = [[0, 0]];
  for (const radius of [r * 0.5, r, r + FEATHER])
    for (let k = 0; k < 12; k++)
      probe.push([
        radius * Math.cos((k / 12) * 2 * Math.PI),
        radius * Math.sin((k / 12) * 2 * Math.PI),
      ]);
  // What the clean surface around the shadow looks like.
  let around = 0,
    seen = 0;
  for (const radius of [
    r + FEATHER + 0.015,
    r + FEATHER + 0.035,
    r + FEATHER + 0.05,
  ])
    for (let k = 0; k < 16; k++) {
      const fx =
        cx +
        a * radius * Math.cos((k / 16) * 2 * Math.PI) +
        b * radius * Math.sin((k / 16) * 2 * Math.PI);
      const fy =
        cy +
        c * radius * Math.cos((k / 16) * 2 * Math.PI) +
        d * radius * Math.sin((k / 16) * 2 * Math.PI);
      if (!inWindow(fx, fy) || !used(fx, fy)) continue;
      const l = lum((Math.floor(fy) * width + Math.floor(fx)) * 4);
      if (l > DARK) {
        around += l;
        seen++;
      }
    }
  const target = seen ? around / seen : 0;
  for (const distance of SHIFTS) {
    if (distance < 2 * (r + FEATHER) + 0.01) continue;
    for (const [dx, dy] of DIRECTIONS) {
      const sx = dx * distance,
        sy = dy * distance;
      const free = job.rivals.every(
        (e) =>
          Math.hypot(job.zone.x + sx - e.x, job.zone.y + sy - e.y) >=
          r + FEATHER + (e.shadow ?? e.r) + 0.02,
      );
      if (!free) continue;
      let total = 0,
        counted = 0;
      let clean = true;
      for (const [ox, oy] of probe) {
        if (!used(cx + a * ox + b * oy, cy + c * ox + d * oy)) continue;
        const fx = cx + a * (sx + ox) + b * (sy + oy),
          fy = cy + c * (sx + ox) + d * (sy + oy);
        if (!inWindow(fx, fy)) {
          clean = false;
          break;
        }
        const l = lum((Math.floor(fy) * width + Math.floor(fx)) * 4);
        if (l <= DARK) {
          clean = false;
          break;
        }
        total += l;
        counted++;
      }
      if (!clean || !counted || total / counted < 0.7 * target) continue;
      // Paint: inside the radius all source, fading out over the feather.
      const reachPx =
        (Math.abs(a) + Math.abs(b) + Math.abs(c) + Math.abs(d)) *
          (r + FEATHER) +
        2;
      const copy = new Uint8ClampedArray(data);
      for (
        let j = Math.max(0, Math.floor(cy - reachPx));
        j < Math.min(height, Math.ceil(cy + reachPx));
        j++
      )
        for (
          let i = Math.max(0, Math.floor(cx - reachPx));
          i < Math.min(width, Math.ceil(cx + reachPx));
          i++
        ) {
          const qx = i + 0.5 - cx,
            qy = j + 0.5 - cy;
          const wx = (d * qx - b * qy) / det,
            wy = (-c * qx + a * qy) / det;
          const dist = Math.hypot(wx, wy);
          if (dist >= r + FEATHER || !used(i + 0.5, j + 0.5)) continue;
          const mix = dist <= r ? 1 : 1 - (dist - r) / FEATHER;
          const sxp = i + 0.5 + a * sx + b * sy,
            syp = j + 0.5 + c * sx + d * sy;
          const at0 = (j * width + i) * 4;
          for (let k = 0; k < 3; k++)
            data[at0 + k] = copy[at0 + k]! * (1 - mix) + at(sxp, syp, k) * mix;
        }
      return true;
    }
  }
  return false;
}

/**
 * Paints the shadows of the jobs out of an atlas image. Gives back a canvas to use
 * in its place, or null when nothing could be painted (the image stays as it is).
 */
export function unbakeImage(
  image: CanvasImageSource & { width: number; height: number },
  jobs: readonly Job[],
): HTMLCanvasElement | null {
  if (!jobs.length || typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = image.width;
  canvas.height = image.height;
  const ctx = canvas.getContext("2d", {
    alpha: false,
    willReadFrequently: true,
  });
  if (!ctx) return null;
  ctx.drawImage(image, 0, 0);
  let done = false;
  for (const job of jobs)
    for (const box of job.pads ?? []) {
      const x = Math.max(0, Math.floor(box[0] * canvas.width) - 2),
        y = Math.max(0, Math.floor(box[1] * canvas.height) - 2);
      const w =
          Math.min(canvas.width, Math.ceil(box[2] * canvas.width) + 2) - x,
        h = Math.min(canvas.height, Math.ceil(box[3] * canvas.height) + 2) - y;
      if (w < 2 || h < 2) continue;
      const pixels = ctx.getImageData(x, y, w, h);
      if (
        fillPad(
          { data: pixels.data, width: w, height: h, x0: x, y0: y },
          canvas,
          box,
        )
      ) {
        ctx.putImageData(pixels, x, y);
        done = true;
      }
    }
  for (const job of jobs) {
    const r = reach(job, canvas.width, canvas.height);
    if (r.w < 4 || r.h < 4) continue;
    const pixels = ctx.getImageData(r.x, r.y, r.w, r.h);
    if (
      stampJob(
        { data: pixels.data, width: r.w, height: r.h, x0: r.x, y0: r.y },
        canvas,
        job,
      )
    ) {
      ctx.putImageData(pixels, r.x, r.y);
      done = true;
    }
  }
  return done ? canvas : null;
}
