import * as T from "three";
import { describe, expect, test } from "vitest";
import type { Eraser } from "../../ui/web/bridge/erase";
import { fillPad, reach, stampJob, unbakeJobs, type Job } from "../../ui/web/bridge/unbake";

const SIZE = 256;
const zone: Eraser = {
  room: 1,
  x: 0,
  y: 0,
  r: 0.17,
  z0: 0.9,
  z1: 1.1,
  shadow: 0.13,
};

// A wooden strip (lit, ~110) on a black atlas, with a dark contact shadow in its middle.
function atlas() {
  const data = new Uint8ClampedArray(SIZE * SIZE * 4);
  for (let y = 0; y < SIZE; y++)
    for (let x = 0; x < SIZE; x++) {
      const o = (y * SIZE + x) * 4;
      const strip = x >= 88 && x < 168;
      let l = strip ? 110 + 3 * Math.sin(y / 9) : 0;
      const d = Math.hypot(x + 0.5 - 128, y + 0.5 - 128);
      if (strip && d < 14) l *= Math.max(0.03, Math.min(1, (d - 8) / 6));
      data.set([l, l * 0.7, l * 0.5, 255], o);
    }
  return data;
}
// 100 px per metre; u follows world y, v follows world x.
const job = (over: Partial<Job> = {}): Job => ({
  zone,
  cu: 0.5,
  cv: 0.5,
  j: [0, 100 / SIZE, 100 / SIZE, 0],
  rivals: [],
  ...over,
});
const lum = (data: Uint8ClampedArray, x: number, y: number) =>
  data[(y * SIZE + x) * 4]!;
const mean = (data: Uint8ClampedArray, r0: number, r1: number) => {
  let sum = 0,
    n = 0;
  for (let y = 0; y < SIZE; y++)
    for (let x = 0; x < SIZE; x++) {
      const d = Math.hypot(x + 0.5 - 128, y + 0.5 - 128);
      if (d >= r0 && d < r1) {
        sum += lum(data, x, y);
        n++;
      }
    }
  return sum / n;
};

describe("stampJob", () => {
  test("paints the dark spot with clean neighbouring wood, without a seam and without leaving the strip", () => {
    const data = atlas();
    const original = new Uint8ClampedArray(data);
    expect(mean(data, 0, 8)).toBeLessThan(20);
    const px = { data, width: SIZE, height: SIZE, x0: 0, y0: 0 };
    expect(stampJob(px, { width: SIZE, height: SIZE }, job())).toBe(true);
    const around = mean(data, 20, 26);
    expect(Math.abs(mean(data, 0, 12) - around) / around).toBeLessThan(0.05);
    // No step along a line through the spot, edge included.
    for (let x = 100; x < 156; x++)
      expect(Math.abs(lum(data, x + 1, 128) - lum(data, x, 128))).toBeLessThan(
        12,
      );
    // Outside the spot and its feather nothing changed.
    for (let y = 0; y < SIZE; y++)
      for (let x = 0; x < SIZE; x++)
        if (Math.hypot(x - 128, y - 128) > 16)
          expect(lum(data, x, y)).toBe(
            lum(original as unknown as Uint8ClampedArray, x, y),
          );
  });

  test("never takes the source from another prop's shadow or from outside the strip", () => {
    const data = atlas();
    const px = { data, width: SIZE, height: SIZE, x0: 0, y0: 0 };
    // Rivals everywhere along the strip leave no clean place.
    const rivals = [-1, 0, 1].flatMap((sx) =>
      [-1, 0, 1].flatMap((sy) =>
        sx || sy
          ? [0.24, 0.3, 0.36, 0.42, 0.5, 0.6, 0.72].map((m): Eraser => ({
              ...zone,
              x: sx * m,
              y: sy * m,
              shadow: 0.12,
            }))
          : [],
      ),
    );
    expect(stampJob(px, { width: SIZE, height: SIZE }, job({ rivals }))).toBe(
      false,
    );
    // A source window that would leave the atlas is refused instead of clamped.
    const narrow = atlas();
    for (let y = 0; y < SIZE; y++)
      for (let x = 0; x < SIZE; x++)
        if (x < 108 || x >= 148)
          narrow.fill(0, (y * SIZE + x) * 4, (y * SIZE + x) * 4 + 3);
    const refused = stampJob(
      { data: narrow, width: SIZE, height: SIZE, x0: 0, y0: 0 },
      { width: SIZE, height: SIZE },
      job(),
    );
    expect(refused).toBe(true);
    expect(
      Math.abs(mean(narrow, 0, 6) - mean(narrow, 16, 19)) /
        mean(narrow, 16, 19),
    ).toBeLessThan(0.1);
  });

  test("works on a window cut out of a larger atlas", () => {
    const data = atlas();
    const region = reach(job(), SIZE, SIZE);
    expect(region.w).toBeLessThanOrEqual(SIZE);
    const win = new Uint8ClampedArray(region.w * region.h * 4);
    for (let y = 0; y < region.h; y++)
      win.set(
        data.subarray(
          ((region.y + y) * SIZE + region.x) * 4,
          ((region.y + y) * SIZE + region.x + region.w) * 4,
        ),
        y * region.w * 4,
      );
    const ok = stampJob(
      {
        data: win,
        width: region.w,
        height: region.h,
        x0: region.x,
        y0: region.y,
      },
      { width: SIZE, height: SIZE },
      job(),
    );
    expect(ok).toBe(true);
    const centre = ((128 - region.y) * region.w + (128 - region.x)) * 4;
    expect(win[centre]!).toBeGreaterThan(90);
  });
});

describe("unbakeJobs", () => {
  test("maps the tabletop under a zone into the atlas, even through a hole in its tessellation", () => {
    // One big plate: u = 0.1 + 0.5 (x + 1), v = 0.2 + 0.25 (y + 1) over Blender x, y (three z = -y).
    const pos = [-1, 0.9, 1, 1, 0.9, 1, 1, 0.9, -1, -1, 0.9, -1];
    const g = new T.BufferGeometry();
    g.setAttribute("position", new T.Float32BufferAttribute(pos, 3));
    const uv: number[] = [];
    for (let i = 0; i < 4; i++)
      uv.push(
        0.1 + 0.5 * (pos[i * 3]! + 1),
        0.2 + 0.25 * (-pos[i * 3 + 2]! + 1),
      );
    g.setAttribute("uv", new T.Float32BufferAttribute(uv, 2));
    const owner = [1 / 255, 0, 0, 1];
    g.setAttribute(
      "color",
      new T.Float32BufferAttribute([...owner, ...owner, ...owner, ...owner], 4),
    );
    g.setIndex([0, 1, 2, 0, 2, 3]);
    const jobs = unbakeJobs(g, new T.Matrix4(), [
      { ...zone, x: 0.2, y: 0.3, z0: 0.9 },
    ]);
    expect(jobs).toHaveLength(1);
    expect(jobs[0]!.j[0]).toBeCloseTo(0.5, 6);
    expect(jobs[0]!.j[1]).toBeCloseTo(0, 6);
    expect(jobs[0]!.j[2]).toBeCloseTo(0, 6);
    expect(jobs[0]!.j[3]).toBeCloseTo(0.25, 6);
    expect(jobs[0]!.cu).toBeCloseTo(0.1 + 0.5 * 1.2, 5);
    expect(jobs[0]!.cv).toBeCloseTo(0.2 + 0.25 * 1.3, 5);
    // A prop on a different floor level is not this plate.
    expect(
      unbakeJobs(g, new T.Matrix4(), [{ ...zone, x: 0.2, y: 0.3, z0: 1.5 }]),
    ).toHaveLength(0);
  });
});

describe("fillPad", () => {
  test("a coaster's black middle takes the colour of its rim", () => {
    const data = new Uint8ClampedArray(SIZE * SIZE * 4);
    for (let y = 0; y < SIZE; y++)
      for (let x = 0; x < SIZE; x++) {
        const d = Math.hypot(x - 128, y - 128);
        data.set(
          d < 12 && d > 6 ? [160, 90, 40, 255] : [0, 0, 0, 255],
          (y * SIZE + x) * 4,
        );
      }
    const box = [
      (128 - 12) / SIZE,
      (128 - 12) / SIZE,
      (128 + 12) / SIZE,
      (128 + 12) / SIZE,
    ];
    expect(
      fillPad(
        { data, width: SIZE, height: SIZE, x0: 0, y0: 0 },
        { width: SIZE, height: SIZE },
        box,
      ),
    ).toBe(true);
    expect(lum(data, 128, 128)).toBeGreaterThan(80);
    expect(lum(data, 128, 128)).toBeCloseTo(160, -1);
    // Outside the coaster's rectangle nothing changes.
    expect(lum(data, 100, 100)).toBe(0);
  });
});
