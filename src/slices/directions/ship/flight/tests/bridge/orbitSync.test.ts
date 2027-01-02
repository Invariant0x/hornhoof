import * as T from "three";
import { describe, expect, test, vi } from "vitest";
import { createFlightClockSync, createOrbitCosmos } from "../../ui/web/bridge/cosmos/orbitSync";
import { sampleCosmos } from "../../ui/web/bridge/cosmos/field";

function makeRig() {
  const el = { dataset: {} as Record<string, string> } as unknown as HTMLElement;
  const scene = new T.Scene();
  const drawSpace = vi.fn(
    (_q: T.Quaternion, _a: number, _s: number, _sc: number, _z: number, distanceKm: number) => {
      const { nebula } = sampleCosmos(distanceKm);
      return {
        nebulaIntensity: nebula.intensity,
        nebulaColor: nebula.color,
        nebulaPhase: nebula.phase,
      };
    },
  );
  const cosmos = createOrbitCosmos({ el, scene, drawSpace });
  const render = (flightSeconds: number | undefined, paused: boolean, time: number) =>
    cosmos.drawAndSync(
      { flightSeconds, motion: true, paused },
      new T.Quaternion(),
      16 / 9,
      time,
      1,
      1,
      time,
    );
  return { el, cosmos, drawSpace, render };
}

describe("orbit flight clock sync on pause, resume, ticks and jumps", () => {
  test("snaps sub-second interpolated flight to exact external seconds on pause, rear view and reload", () => {
    const rig = makeRig();
    rig.render(17, false, 10);
    expect(rig.el.dataset.flightKm).toBe("1751");
    expect(rig.el.dataset.nebulaPhase).toBe("none");

    // Sub-second interpolation moves ahead while flying.
    rig.render(17, false, 10.06);
    expect(rig.el.dataset.flightKm).toBe("1757");
    expect(rig.cosmos.checkDirty({ flightSeconds: 17, motion: true, paused: false }, false)).toBe(false);

    // Pause arrives with unchanged flightSeconds=17: must mark dirty and snap to 1751 immediately.
    expect(rig.cosmos.checkDirty({ flightSeconds: 17, motion: true, paused: true }, false)).toBe(true);
    rig.render(17, true, 10.06);
    expect(rig.el.dataset.flightKm).toBe("1751");

    // Repeated paused redraw (e.g. rear camera preset) stays pinned at 1751.
    rig.render(17, true, 10.06);
    expect(rig.el.dataset.flightKm).toBe("1751");

    // Reload (fresh instance) matches exactly with zero jump.
    const reloaded = makeRig();
    reloaded.render(17, true, 0);
    expect(reloaded.el.dataset.flightKm).toBe("1751");
  });

  test("pause -> play starts at exact external seconds and interpolates smoothly forward", () => {
    const rig = makeRig();
    rig.render(17, true, 10);
    expect(rig.el.dataset.flightKm).toBe("1751");

    expect(rig.cosmos.checkDirty({ flightSeconds: 17, motion: true, paused: false }, false)).toBe(true);
    rig.render(17, false, 10);
    expect(rig.el.dataset.flightKm).toBe("1751");

    rig.render(17, false, 10.5);
    expect(rig.el.dataset.flightKm).toBe(String(Math.floor(17.5 * 103)));
  });

  test("regular 1s running ticks keep smooth interpolation without snapping backward", () => {
    const sync = createFlightClockSync();
    expect(sync.resolveSeconds(17, false, 10)).toEqual({ seconds: 17, snapped: true });
    // Local interpolation slightly ahead of external 18s tick (18.02 vs 18.00).
    const before = sync.resolveSeconds(17, false, 11.02);
    expect(before.seconds).toBeCloseTo(18.02, 5);
    const onTick = sync.resolveSeconds(18, false, 11.02);
    expect(onTick.snapped).toBe(false);
    expect(onTick.seconds).toBeGreaterThan(18.0);
    expect(onTick.seconds).toBeLessThan(before.seconds);
    expect(onTick.seconds).toBeCloseTo(18.013, 5);
  });

  test("large external clock jumps snap immediately and sync nebulaPhase", () => {
    const rig = makeRig();
    rig.render(17, false, 10);
    expect(rig.el.dataset.flightKm).toBe("1751");
    expect(rig.el.dataset.nebulaPhase).toBe("none");

    // Running jump into Amber Nebula (66s * 103 = 6798 km).
    rig.render(66, false, 10.1);
    expect(rig.el.dataset.flightKm).toBe("6798");
    expect(rig.el.dataset.nebulaPhase).toBe("inside");

    // Paused jump out of nebula.
    rig.render(120, true, 10.1);
    expect(rig.el.dataset.flightKm).toBe("12360");
    expect(rig.el.dataset.nebulaPhase).toBe("none");
  });
});

test("clock correction and a paused orbit keep the same visible cloud instead of reversing it", () => {
  const rig = makeRig();
  const distance = () => rig.drawSpace.mock.calls.at(-1)![5];
  rig.render(65, false, 10);
  rig.render(65, false, 11.08);
  const before = distance();
  rig.render(66, false, 11.08);
  expect(distance()).toBe(before);
  rig.render(66, true, 11.08);
  expect(distance()).toBe(before);
  rig.render(66, true, 12);
  expect(distance()).toBe(before);
  rig.render(66, false, 12.02);
  expect(distance() - before).toBeLessThan(2.5);
  expect(distance()).toBeGreaterThan(before);
});

test("with game mode off (still), celestial bodies stand still while flight seconds advance", () => {
  const rig = makeRig();
  const distance = () => rig.drawSpace.mock.calls.at(-1)![5];
  const draw = (state: Parameters<typeof rig.cosmos.drawAndSync>[0], time = 10) =>
    rig.cosmos.drawAndSync(state, new T.Quaternion(), 16 / 9, time, 1, 1, time);

  draw({ flightSeconds: 65, motion: false, paused: false, still: true });
  expect(distance()).toBe(65 * 103);

  for (const flightSeconds of [66, 67, 68]) {
    const state = { flightSeconds, motion: false, paused: false, still: true };
    expect(rig.cosmos.checkDirty(state, false)).toBe(false);
    draw(state);
    expect(distance()).toBe(65 * 103);
  }

  const resumed = { flightSeconds: 68, motion: true, paused: false, still: false };
  expect(rig.cosmos.checkDirty(resumed, false)).toBe(true);
  draw(resumed);
  expect(distance()).toBe(68 * 103);
});
