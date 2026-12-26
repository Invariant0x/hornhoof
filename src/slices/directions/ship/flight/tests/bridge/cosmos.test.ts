import { describe, expect, test } from "vitest";
import { travelOffsets } from "../../ui/web/bridge/space";
import { sampleCosmos } from "../../ui/web/bridge/cosmos/field";
import { findSector } from "../../ui/web/bridge/cosmos/sectors";
import {
  KM_PER_SECOND,
  MAX_HERO_ANGULAR_RADIUS,
  ROCK_KINDS,
  SAFE_CLEARANCE_RADIUS,
} from "../../ui/web/bridge/cosmos/types";

describe("deterministic visual cosmos safety and repeatability (F86)", () => {
  test("same distanceKm produces byte-identical cosmos snapshots", () => {
    for (const km of [0, 1850, 4100, 6800, 10200, 245_000, 100_000_000]) {
      expect(JSON.stringify(sampleCosmos(km))).toBe(JSON.stringify(sampleCosmos(km)));
    }
    expect(KM_PER_SECOND).toBe(103);
  });

  test("belt exposes all 4 rock kinds, safe clearance, bounded angular size, 3-axis spin, and shard debris", () => {
    const seenKinds = new Set<string>();
    let maxAvoidance = 0;
    const samples: number[] = [];
    for (let km = 0; km <= 12_000; km += 150) samples.push(km);
    for (let km = 50_000; km <= 300_000; km += 7_300) samples.push(km);
    for (let km = 100_000_000; km <= 100_040_000; km += 1_100) samples.push(km);

    for (const km of samples) {
      const cosmos = sampleCosmos(km);
      expect(cosmos.planets.length).toBeLessThanOrEqual(1);
      expect(cosmos.debris.length).toBe(7);
      maxAvoidance = Math.max(maxAvoidance, Math.hypot(...cosmos.avoidance));
      for (const rock of cosmos.asteroids) {
        seenKinds.add(rock.kind);
        const dist = Math.hypot(...rock.position);
        expect(dist - rock.radius).toBeGreaterThanOrEqual(SAFE_CLEARANCE_RADIUS - 0.01);
        expect(rock.clearance).toBeGreaterThanOrEqual(SAFE_CLEARANCE_RADIUS - 0.01);
        expect(rock.radius / dist).toBeLessThanOrEqual(MAX_HERO_ANGULAR_RADIUS + 0.002);
        expect(Math.hypot(...rock.spinVec)).toBeGreaterThan(0);
      }
      for (const deb of cosmos.debris) {
        expect(Math.hypot(...deb.position)).toBeGreaterThanOrEqual(22);
        expect(deb.radius).toBeLessThanOrEqual(0.55);
        expect(deb.scale[0]).toBeGreaterThan(deb.scale[1]);
        expect(Math.hypot(...deb.spinVec)).toBeGreaterThan(0);
      }
    }
    for (const kind of ROCK_KINDS) expect(seenKinds.has(kind)).toBe(true);
    expect(maxAvoidance).toBeGreaterThan(1);
  });
});

describe("nebula lifecycle and long-distance uniqueness (F86)", () => {
  test("nebula goes through full none -> approaching -> entering -> inside -> exiting -> none cycle", () => {
    const start = sampleCosmos(0).nebula;
    const approach = sampleCosmos(4_000).nebula;
    const enter = sampleCosmos(4_650).nebula;
    const inside = sampleCosmos(6_800).nebula;
    const exit = sampleCosmos(10_400).nebula;
    const clear = sampleCosmos(11_950).nebula;

    expect(start.phase).toBe("none");
    expect(start.intensity).toBe(0);
    expect(start.layers).toHaveLength(0);
    expect(approach.phase).toBe("approaching");
    expect(approach.intensity).toBeGreaterThan(0);
    expect(approach.center[0]).toBeGreaterThan(0);
    expect(approach.layers.length).toBe(16);
    expect(enter.phase).toBe("entering");
    expect(enter.intensity).toBeGreaterThan(approach.intensity);
    expect(inside.phase).toBe("inside");
    expect(inside.intensity).toBeGreaterThan(0.5);
    expect(Math.abs(inside.center[0])).toBeLessThan(20);
    expect(exit.phase).toBe("exiting");
    expect(exit.center[0]).toBeLessThan(0);
    expect(clear.phase).toBe("none");
    expect(clear.intensity).toBe(0);
    expect(clear.layers).toHaveLength(0);
  });

  test("no short repetition across 120 samples from 0 to 105 000 000 km", () => {
    const fingerprints = new Set<string>();
    const zones = new Set<number>();
    for (let i = 0; i < 120; i++) {
      const km = Math.round((i / 119) * 105_000_000);
      const sector = findSector(km);
      const cosmos = sampleCosmos(km);
      zones.add(sector.index);
      fingerprints.add(JSON.stringify([sector.index, cosmos.planets[0]?.colorA ?? "", cosmos.nebula.color, cosmos.asteroids[0]?.id ?? ""]));
    }
    expect(zones.size).toBeGreaterThan(100);
    expect(fingerprints.size).toBeGreaterThan(100);
  });
});

test("cloud scale, position and opacity remain continuous at every stage of near and distant crossings", () => {
  for (const km of [0, 18_000, 310_000, 100_000_000]) {
    const { index, nebulaStartKm: a, nebulaEndKm: b, nebulaPeakKm: peak } = findSector(km);
    const edges = index === 0 ? [4500, 4800, peak, 9200] : [.2, .3, .5, .72].map(t => a + (b - a) * t);
    for (const edge of [a, ...edges, b]) {
      const before = sampleCosmos(edge - .001).nebula;
      const after = sampleCosmos(edge + .001).nebula;
      expect(Math.abs(before.intensity - after.intensity)).toBeLessThan(.00001);
      if (edge === a || edge === b) {
        expect([...before.layers, ...after.layers].every(l => l.opacity < .00001)).toBe(true);
        continue;
      }
      expect(before.radius).toBeGreaterThan(150);
      for (const [i, l] of before.layers.entries()) {
        const next = after.layers[i]!;
        expect(next.id).toBe(l.id);
        expect(next.size).toBe(l.size);
        expect(Math.abs(l.opacity - next.opacity)).toBeLessThan(.00001);
        expect(l.position.every((x, j) => Math.abs(x - next.position[j]!) < .001)).toBe(true);
        if (i > 0) expect(l.depthWeight).toBeGreaterThan(before.layers[i - 1]!.depthWeight);
      }
    }
  }
});

test("the moving layers remain continuous at wraps, including the former million-km reset", () => {
  expect(travelOffsets(0)).toEqual({ far: 0, mid: 0, near: 0 });
  const sample = travelOffsets(103);
  expect(sample.near).toBeGreaterThan(sample.mid);
  expect(sample.mid).toBeGreaterThan(sample.far);
  for (const km of [613, 4_373, 69_269, 1_000_000, 100_000_000, 613 * 10_000_000]) {
    const before = travelOffsets(km - .01);
    const after = travelOffsets(km + .01);
    for (const layer of ["far", "mid", "near"] as const) {
      const delta = (after[layer] - before[layer] + 1) % 1;
      expect(delta).toBeGreaterThan(0);
      expect(delta).toBeLessThan(.00004);
    }
  }
});
