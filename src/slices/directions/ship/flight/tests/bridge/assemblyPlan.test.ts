import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { afterEach, expect, test, vi } from "vitest";
import type { Furnishing, FurnitureMove } from "@contract";
import inventory from "../../ui/web/assets/models/furniture.json";
import { assemblyAssets } from "../../ui/web/bridge/assemblyAssets";
import { assemblyChanges, driveClearance, frameFor, selectAssembly } from "../../ui/web/bridge/assemblyPlan";
import { fits, place, restorePlan } from "../../ui/web/bridge/docking";
import { layout } from "../../ui/web/bridge/hull/profile";
import type { Yard } from "../../ui/web/bridge/orbit";
import { resolvePlan } from "../../ui/web/bridge/plan";

function bridge(plan = resolvePlan(1)) {
  const yard: Yard = {
    plan, site: null, busy: false, open: false,
    toggle: vi.fn(), change: vi.fn(),
    construction: () => ({ update: vi.fn(), dispose: vi.fn() }),
    connect: () => ({ update: vi.fn(), dispose: vi.fn() }),
  };
  return { yard, count: plan.ids.length };
}

test("normal refreshes, camera, roof and pause keep the mounted single cabin and its two physical jets", () => {
  const state = { ...bridge(), paused: false, pinRoof: true, zoom: 1 };
  const current = selectAssembly(state, false);
  expect(current.starter).toBe(true);
  const frame = frameFor(current, layout(current.plan));
  expect(frame.thrusters.map(t => [t.x, t.y, t.z, t.radius])).toEqual([
    [expect.closeTo(-3.6455), expect.closeTo(-4.06), .51, .43],
    [expect.closeTo(-3.6455), expect.closeTo(-.68), .51, .43],
  ]);
  for (let i = 0; i < 120; i++) {
    state.paused = i > 60;
    state.pinRoof = i < 30;
    state.zoom += .1;
    if (i % 10 === 0) state.yard = { ...state.yard, plan: resolvePlan(1) };
    expect(selectAssembly(state, false, current)).toBe(current);
  }
  expect(selectAssembly(state, true, current).starter).toBe(false);
});

test("cancel restores the pilot, gap slides keep the anchored frame, and handoff happens exactly at 68%", () => {
  const state = bridge();
  const start = selectAssembly(state, false);
  const yard = state.yard;
  const first = fits(yard.plan, 10).find(p => p.out.key === "1.0")!;
  yard.placement = first;
  const draft = selectAssembly(state, false, start);
  expect(draft.starter).toBe(false);
  expect(driveClearance(draft, layout(yard.plan)).thrust).toEqual([]);
  yard.selection = {
    current: first, locked: true, choices: [first], cancel: vi.fn(), confirm: vi.fn(),
    latch: vi.fn(), offset: vi.fn(), rotate: vi.fn(), togglePassage: vi.fn(),
  };
  const anchor = selectAssembly(state, false, draft);
  expect(assemblyChanges(anchor, draft).frame).toBe(true);
  yard.placement = place(yard.plan, first.out, first.entry, 3);
  const slide = selectAssembly(state, false, anchor);
  expect(assemblyChanges(slide, anchor)).toEqual({ rooms: false, crew: false, frame: false, geometry: false });
  expect(frameFor(slide, layout(yard.plan))).toEqual(frameFor(anchor, layout(yard.plan)));
  yard.placement = undefined;
  yard.selection = undefined;
  const cancelled = selectAssembly(state, false, slide);
  expect(cancelled.starter).toBe(true);
  expect(assemblyChanges(cancelled, slide).rooms).toBe(true);
  yard.placement = first;
  yard.site = { room: first.room, from: first.link.start, to: first.link.end, reduced: false, progress: 0 };
  const job = selectAssembly(state, false, draft);
  expect(job.building).toBe(true);
  yard.site.progress = .679;
  expect(selectAssembly(state, false, job)).toBe(job);
  yard.site.progress = .68;
  const handoff = selectAssembly(state, false, job);
  expect(assemblyChanges(handoff, job)).toEqual({ rooms: false, crew: false, frame: false, geometry: true });
});

test("an equal module count cannot mask changed joins or moved and hidden furniture", () => {
  const joint = { id: 10, parent: "1.2", entry: "10.1", gap: 1 };
  const state = bridge(restorePlan([1, 10], [joint]));
  const docked = selectAssembly(state, false);
  state.yard.plan = restorePlan([1, 10], [{ ...joint, gap: 2 }]);
  expect(assemblyChanges(selectAssembly(state, false, docked), docked).rooms).toBe(true);
  const source = inventory.entries.find(item => item.code === 2)! as Furnishing;
  const chair: FurnitureMove = { code: 2, room: 1, x: 4, y: -2.5, turn: 1, source };
  const single = bridge({ ...resolvePlan(1), furniture: [chair] });
  const moved = selectAssembly(single, false);
  expect(moved.starter, "a table the crew has moved keeps the new cabin").toBe(true);
  single.yard.plan.furniture = [{ ...chair, hidden: true }];
  const hidden = selectAssembly(single, false, moved);
  expect(assemblyChanges(hidden, moved)).toEqual({ rooms: false, crew: true, frame: false, geometry: true });
  single.yard.plan.furniture = [];
  expect(selectAssembly(single, false, hidden).starter).toBe(true);
});

afterEach(() => vi.restoreAllMocks());

test("pilot startup skips old maps, cancelled previews do not fail the pilot or duplicate loads", () => {
  const textures = vi.spyOn(T.TextureLoader.prototype, "load").mockImplementation(() => new T.Texture());
  const glb = vi.spyOn(GLTFLoader.prototype, "load").mockImplementation(() => {});
  const assets = assemblyAssets(4, vi.fn(), vi.fn(), vi.fn());
  const pilot = selectAssembly(bridge(), false);
  const legacy = selectAssembly(bridge(resolvePlan(2)), false);
  expect(assets.prepare(pilot)).toBe("empty");
  expect(textures).not.toHaveBeenCalled();
  expect(glb).not.toHaveBeenCalled();
  for (let i = 0; i < 60; i++) expect(assets.prepare(legacy)).toBe("loading");
  expect(textures).toHaveBeenCalledTimes(2);
  expect(glb).toHaveBeenCalledOnce();
  glb.mock.calls[0]![3]!(new Error("cancelled preview"));
  expect(assets.prepare(pilot)).toBe("empty");
  expect(assets.prepare(legacy)).toBe("failed");
  assets.dispose();
});

test("late model completion after unmount only releases the asset", () => {
  vi.spyOn(T.TextureLoader.prototype, "load").mockImplementation(() => new T.Texture());
  const glb = vi.spyOn(GLTFLoader.prototype, "load").mockImplementation(() => {});
  const mount = vi.fn(), release = vi.fn();
  const assets = assemblyAssets(4, vi.fn(), mount, release);
  assets.prepare(selectAssembly(bridge(resolvePlan(5)), false));
  expect(glb).toHaveBeenCalledTimes(2);
  assets.dispose();
  for (const [, done] of glb.mock.calls) done({ scene: new T.Group() } as Parameters<typeof done>[0]);
  expect(mount).not.toHaveBeenCalled();
  expect(release).toHaveBeenCalledTimes(2);
});

test("an assembled ship waits for its own finish maps, even if its mesh is ready", () => {
  const pending: (() => void)[] = [];
  vi.spyOn(T.TextureLoader.prototype, "load").mockImplementation(function (this: T.TextureLoader, url) {
    this.manager.itemStart(url);
    pending.push(() => this.manager.itemEnd(url));
    return new T.Texture();
  });
  const glb = vi.spyOn(GLTFLoader.prototype, "load").mockImplementation(function (this: GLTFLoader, url, done) {
    this.manager.itemStart(url);
    done({ scene: new T.Group() } as Parameters<typeof done>[0]);
    this.manager.itemEnd(url);
  });
  const assets = assemblyAssets(4, vi.fn(), vi.fn(), vi.fn());
  const legacy = selectAssembly(bridge(resolvePlan(4)), false);
  expect(assets.prepare(legacy)).toBe("loading");
  pending[0]!();
  expect(assets.prepare(legacy)).toBe("loading");
  pending[1]!();
  expect(assets.prepare(legacy)).toBe("ready");
  assets.prepare(selectAssembly(bridge(), false));
  expect(assets.prepare(legacy)).toBe("ready");
  expect(glb).toHaveBeenCalledOnce();
  assets.dispose();
});
