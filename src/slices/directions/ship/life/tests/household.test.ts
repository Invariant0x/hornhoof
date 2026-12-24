import * as T from "three";
import { expect, test, vi } from "vitest";
import type { FurnitureMove, LifeItem, LifePerson, LifeSnapshot, LifeSurface } from "@contract";
import { people } from "../ui/web/crew";
import { Watch, sleeping } from "../ui/web/watch";
import type { Layout } from "../ui/web/routes";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
const quarters = { id: 10, x: -5.2805, y: -2.47, w: 7.079, d: 5.31 };
const links: Layout["links"] = [
  { a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true },
];
const plain: Layout = { rooms: [pilot, quarters], links };
const ids = new Set([1, 10]);
const roster = new Set(["captain", "ana"]);

const counter: LifeSurface = {
  id: "01-counter",
  room: 1,
  kind: "counter",
  slots: [[5.47, -0.5, 1.026], [5.47, -0.9, 1.026]],
  approach: [4.964, -1.869],
  seats: [],
};
const sink: LifeSurface = {
  id: "01-sink",
  room: 1,
  kind: "sink",
  slots: [[3.614, -0.734, 0.89]],
  approach: [3.614, -1.5],
  seats: [],
};
const pilotTable: LifeSurface = {
  id: "01-pilot-table",
  room: 1,
  kind: "table",
  furniture: 2,
  slots: [[4.37, -2.414, 0.9465], [5.074, -2.472, 0.9465]],
  approach: [6.14, -2.615],
  seats: ["tea", "break"],
};
const traits: LifePerson["traits"] = { patience: 3, tidiness: 3, sociability: 3, chronotype: "even", drink: "tea", habits: [] };
const needs = { energy: 1, nourishment: 1, social: 1, comfort: 1 };
function person(id: string, over: Partial<LifePerson> = {}): LifePerson {
  return { id, name: id, traits, needs, room: 1, activity: "rest", motive: "x", ...over };
}
const mug = (over: Partial<LifeItem> = {}): LifeItem => ({
  id: "mug-ana",
  kind: "mug",
  home: "01-counter",
  owner: "ana",
  state: "clean",
  at: { surface: "01-counter", slot: 0 },
  ...over,
});
function snapshot(people: LifePerson[], items: LifeItem[] = []): LifeSnapshot {
  return {
    revision: 1,
    seconds: 0,
    paused: false,
    initiative: true,
    people,
    items,
    surfaces: [counter, sink, pilotTable],
    goods: { tea: 1, cocoa: 1, rations: 1, reserve: 1, order: 1 },
    events: [],
    initiatives: [],
  };
}
const step = (over: Partial<NonNullable<LifePerson["step"]>>): NonNullable<LifePerson["step"]> => ({
  kind: "go",
  room: 1,
  since: 0,
  until: 999,
  ...over,
});
function run(layout: Layout, life: LifeSnapshot | undefined, time: number, opts: { work?: string[] } = {}) {
  const watch = new Watch(ids, layout);
  const work = opts.work ? new Set(opts.work) : undefined;
  watch.advance(0, work ? "work" : "idle", work, roster, life);
  watch.advance(time, work ? "work" : "idle", work, roster, life);
  return watch;
}
const pose = (watch: Watch, id: string) => watch.poses().find((p) => p.id === id)!;
const dist = (a: { x: number; z: number }, b: { x: number; z: number }) => Math.hypot(a.x - b.x, a.z - b.z);

test("an idle crew member sits where the server puts them", () => {
  const life = snapshot([person("ana", { activity: "drink", step: step({ kind: "use", seat: "break", surface: "01-pilot-table" }) })]);
  const watch = run(plain, life, 60);
  expect(pose(watch, "ana")).toMatchObject({ site: "break", settled: 1, lifeDriven: true });
  expect(watch.seats().find((s) => s.id === "break")?.occupiedBy).toBe("ana");
});

test("a taken seat sends the person to the surface instead of stealing it", () => {
  const life = snapshot([
    person("ana", { activity: "drink", step: step({ kind: "use", seat: "break", surface: "01-pilot-table" }) }),
    person("captain", { activity: "drink", step: step({ kind: "use", seat: "break", surface: "01-pilot-table" }) }),
  ]);
  const watch = run(plain, life, 60);
  const sites = watch.poses().map((p) => p.site);
  expect(sites.filter((s) => s === "break")).toHaveLength(1);
  // The other one stands at the table instead of sharing the chair.
  expect(sites.filter((s) => s.startsWith("spot"))).toHaveLength(1);
});

test("a surface step walks to its approach and faces the slot", () => {
  const life = snapshot([person("ana", { activity: "wash", step: step({ kind: "wash", surface: "01-sink" }) })]);
  const watch = run(plain, life, 80);
  const p = pose(watch, "ana");
  expect(p.site.startsWith("spot")).toBe(true);
  expect(dist(p, { x: 3.614, z: 1.5 })).toBeLessThan(0.45);
  expect(p.chore).toMatchObject({ kind: "wash", top: 0.89 });
  // Standing at the sink: the yaw points along +Z towards the basin at z=0.734.
  const toward = Math.atan2(p.z - 0.734, 3.614 - p.x);
  expect(Math.cos(p.yaw - toward)).toBeGreaterThan(0.95);
});

test("server sleep uses the existing berth logic", () => {
  const life = snapshot([person("ana", { activity: "sleep" })]);
  const watch = run(plain, life, 120);
  expect(sleeping(pose(watch, "ana").site)).toBe(true);
  expect(pose(watch, "ana").lifeDriven).toBeFalsy();
});

test("without a snapshot, or without a LifePerson, the old timetable runs unchanged", () => {
  const base = run(plain, undefined, 90);
  const stranger = run(plain, snapshot([person("nobody", { activity: "drink", step: step({ seat: "tea" }) })]), 90);
  for (const watch of [base, stranger])
    expect(watch.poses().map((p) => [p.id, p.site, +p.x.toFixed(3), +p.z.toFixed(3)])).toEqual(
      base.poses().map((p) => [p.id, p.site, +p.x.toFixed(3), +p.z.toFixed(3)]),
    );
  expect(stranger.poses().every((p) => !p.lifeDriven)).toBe(true);
});

test("a captain's order and assigned work take priority over household life", () => {
  const life = snapshot([person("ana", { activity: "drink", step: step({ kind: "use", seat: "break" }) })]);
  const ordered = new Watch(ids, plain);
  ordered.advance(0, "idle", undefined, roster, life);
  expect(ordered.command("ana", { type: "sit", seat: "cup" })).toBe(true);
  ordered.advance(90, "idle", undefined, roster, life);
  expect(pose(ordered, "ana").site).toBe("cup");
  expect(pose(ordered, "ana").lifeDriven).toBeFalsy();
  const far = snapshot([person("ana", { activity: "drink", step: step({ kind: "use", seat: "cupWest" }) })]);
  const working = run(plain, far, 70, { work: ["ana"] });
  expect(pose(working, "ana").lifeDriven).toBeFalsy();
  expect(pose(working, "ana").site).not.toBe("cupWest");
});

test("an item stays on its surface until its carrier arrives, and is carried until the destination", () => {
  const take = (holding?: string, over: Partial<LifePerson> = {}, at?: LifeItem["at"]) =>
    snapshot(
      [person("ana", { activity: "tidy", holding, step: step({ kind: "pick", surface: "01-counter", item: "mug-ana" }), ...over })],
      [mug({ at: at ?? (holding ? { person: "ana" } : { surface: "01-counter", slot: 0 }) })],
    );
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, snapshot([person("ana", { activity: "rest" })], [mug()]));
  const shelf = () => watch.itemPlaces().find((p) => p.item.id === "mug-ana")!;
  const slot = (() => {
    const place = shelf();
    return "at" in place ? { ...place.at } : undefined;
  })()!;
  expect(slot).toMatchObject({ y: 1.026 });
  // The server has already handed the mug over, but the figure is still far
  // from the counter: the mug does not leave it.
  watch.advance(0.3, "idle", undefined, roster, take("mug-ana"));
  expect(dist(pose(watch, "ana"), slot)).toBeGreaterThan(1.1);
  expect(shelf()).toMatchObject({ at: slot });
  let t = 0.3;
  while (!("hand" in shelf()) && t < 90) watch.advance((t += 0.5), "idle", undefined, roster, take("mug-ana"));
  expect(shelf()).toMatchObject({ hand: "ana" });
  expect(dist(pose(watch, "ana"), slot)).toBeLessThan(1.6);
  // Now the server puts it down at the sink; the figure is still at the counter.
  const sunk = take(undefined, { activity: "wash", step: step({ kind: "wash", surface: "01-sink", item: "mug-ana" }) }, { surface: "01-sink", slot: 0 });
  watch.advance((t += 0.2), "idle", undefined, roster, sunk);
  expect(shelf()).toMatchObject({ hand: "ana" });
  for (let i = 0; i < 400 && !("at" in shelf()); i++) watch.advance((t += 0.5), "idle", undefined, roster, sunk);
  const final = shelf();
  expect("at" in final).toBe(true);
  if ("at" in final) {
    expect(final.at.x).toBeCloseTo(3.614, 2);
    expect(final.at.z).toBeCloseTo(0.734, 2);
    expect(final.at.y).toBeCloseTo(0.89, 3);
  }
  expect(dist(pose(watch, "ana"), { x: 3.614, z: 1.5 })).toBeLessThan(0.6);
});

test("an item on moved furniture follows it with the room and furniture pose", () => {
  const table: FurnitureMove = {
    code: 2,
    room: 10,
    x: -5.063,
    y: -3.31,
    turn: 1,
    source: {
      code: 2,
      key: "pilot-table",
      room: 1,
      gate: 140,
      pivot: [4.747, -2.505],
      bounds: [4.12, -3.3305, 5.8145, -1.7595],
      seats: ["tea", "break"],
    },
  };
  const life = snapshot([], [mug({ id: "m", at: { surface: "01-pilot-table", slot: 0 } })]);
  const at = (layout: Layout) => {
    const watch = new Watch(ids, layout);
    watch.advance(0, "idle", undefined, roster, life);
    const place = watch.itemPlaces()[0]!;
    return "at" in place ? place.at : undefined;
  };
  const home = at(plain)!;
  expect(home.x).toBeCloseTo(4.37, 3);
  expect(home.z).toBeCloseTo(2.414, 3);
  const moved = at({ ...plain, furniture: [table] })!;
  // Quarter turn about the pivot, then the table's new place in room 10.
  const dx = 4.37 - 4.747,
    dz = 2.414 - 2.505;
  expect(dist(moved, { x: -5.063, z: 3.31 })).toBeCloseTo(Math.hypot(dx, dz), 3);
  expect(moved.y).toBeCloseTo(0.9465, 4);
  expect(moved.yaw).not.toBeCloseTo(home.yaw);
  // Hidden furniture removes its items from the scene instead of leaving them behind.
  const hidden = new Watch(ids, { ...plain, furniture: [{ ...table, hidden: true }] });
  hidden.advance(0, "idle", undefined, roster, life);
  expect(hidden.itemPlaces()).toHaveLength(0);
});

test("the figure draws the real mug in its hand and hides the built-in cup", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(ids, plain);
  const life = snapshot(
    [person("ana", { activity: "drink", holding: "mug-ana", step: step({ kind: "use", seat: "break", item: "mug-ana" }) })],
    [mug({ state: "full", at: { person: "ana" } })],
  );
  const scene = (team.items() as unknown as { root: T.Object3D }).root.parent!;
  for (const t of [0, 70]) team.advance(t, false, "idle", undefined, roster, undefined, life);
  scene.updateMatrixWorld(true);
  const group = team.items().group("mug-ana")!;
  expect(group.visible).toBe(true);
  const actor = team.actors.get("ana")!;
  const cup = actor.getObjectByName("cup")!;
  expect(cup.scale.x).toBeLessThan(0.01);
  const head = actor.getObjectByName("head")!.getWorldPosition(new T.Vector3());
  const world = group.getWorldPosition(new T.Vector3());
  expect(world.distanceTo(head)).toBeLessThan(0.9);
  expect(world.y).toBeGreaterThan(0.5);
  // Without a snapshot nothing extra is drawn.
  team.advance(71, false, "idle", undefined, roster);
  expect(team.items().drawn).toEqual([]);
});

test("changing only the step kind at the same surface changes the gesture, not the route", () => {
  const at = (kind: "wash" | "fill") =>
    snapshot([person("ana", { activity: "wash", step: step({ kind, surface: "01-sink" }) })]);
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, at("wash"));
  watch.advance(80, "idle", undefined, roster, at("wash"));
  const before = pose(watch, "ana");
  expect(before.chore?.kind).toBe("wash");
  const site = before.site,
    x = before.x,
    z = before.z;
  watch.advance(80.5, "idle", undefined, roster, at("fill"));
  const after = pose(watch, "ana");
  expect(after.chore?.kind).toBe("fill");
  expect([after.site, after.x, after.z]).toEqual([site, x, z]);
  expect(after.settled).toBe(1);
});

test("a seated reader holds the real tablet where the built-in slate would be", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(ids, plain);
  const life = snapshot(
    [person("ana", { activity: "read", holding: "tab", step: step({ kind: "use", seat: "break", item: "tab" }) })],
    [{ id: "tab", kind: "tablet", home: "01-counter", state: "in-use", at: { person: "ana" } }],
  );
  for (const t of [0, 70]) team.advance(t, false, "idle", undefined, roster, undefined, life);
  const group = team.items().group("tab")!;
  expect(group.visible).toBe(true);
  const seat = team.seats().find((s) => s.id === "break")!;
  const at = group.getWorldPosition(new T.Vector3());
  expect(Math.hypot(at.x - seat.x, at.z - seat.z)).toBeLessThan(0.8);
  expect(at.y).toBeGreaterThan(0.7);
  expect(at.y).toBeLessThan(1.3);
});

test("closed lockers hide their items; pick opens the door and puts the item in hand, put hides it again", () => {
  const locker: LifeSurface = {
    id: "01-locker",
    room: 1,
    kind: "locker",
    slots: [],
    approach: [3.2, -1.6],
    seats: [],
  };
  const flask: LifeItem = { id: "box", kind: "toolkit", home: "01-locker", state: "clean", at: { surface: "01-locker", slot: 0 } };
  const make = (over: Partial<LifePerson>, at: LifeItem["at"]) => ({
    ...snapshot([person("ana", { activity: "tidy", ...over })], [{ ...flask, at }]),
    surfaces: [counter, sink, pilotTable, locker],
  });
  const watch = new Watch(ids, plain);
  const inside = make({}, { surface: "01-locker", slot: 0 });
  watch.advance(0, "idle", undefined, roster, inside);
  expect(watch.itemPlaces()).toHaveLength(0);
  const picking = (holding?: string) =>
    make({ holding, step: step({ kind: "pick", surface: "01-locker", item: "box" }) }, holding ? { person: "ana" } : { surface: "01-locker", slot: 0 });
  let t = 0;
  // The server has already given the box away; nothing appears while the figure walks.
  watch.advance((t += 0.3), "idle", undefined, roster, picking("box"));
  expect(watch.itemPlaces()).toHaveLength(0);
  while (!watch.itemPlaces().length && t < 120) watch.advance((t += 0.5), "idle", undefined, roster, picking("box"));
  expect(watch.itemPlaces()[0]).toMatchObject({ hand: "ana" });
  expect(pose(watch, "ana").chore).toMatchObject({ kind: "open", top: 0.5 });
  // Put it back: the box is carried until arrival, then disappears into the locker.
  const back = make({ step: step({ kind: "put", surface: "01-locker", item: "box" }) }, { surface: "01-locker", slot: 0 });
  watch.advance((t += 0.2), "idle", undefined, roster, back);
  for (let i = 0; i < 200 && watch.itemPlaces().length; i++) watch.advance((t += 0.5), "idle", undefined, roster, back);
  expect(watch.itemPlaces()).toHaveLength(0);
});

test("a cup in use that lies on another surface is not fetched into the hand", () => {
  const far = (surface: string) =>
    snapshot(
      [person("ana", { activity: "drink", step: step({ kind: "use", seat: "break", surface, item: "mug-ana" }) })],
      [mug({ state: "in-use", at: { surface: "01-counter", slot: 0 } })],
    );
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, far("01-pilot-table"));
  watch.advance(80, "idle", undefined, roster, far("01-pilot-table"));
  expect(pose(watch, "ana").site).toBe("break");
  expect(watch.itemPlaces()[0]).toMatchObject({ at: { y: 1.026 } });
  expect(pose(watch, "ana").carry).toBeUndefined();
  // On its own surface the cup does go into the hand once the person has arrived.
  const here = new Watch(ids, plain);
  const onTable = snapshot(
    [person("ana", { activity: "drink", step: step({ kind: "use", seat: "break", surface: "01-pilot-table", item: "mug-ana" }) })],
    [mug({ state: "in-use", at: { surface: "01-pilot-table", slot: 0 } })],
  );
  here.advance(0, "idle", undefined, roster, onTable);
  here.advance(80, "idle", undefined, roster, onTable);
  expect(pose(here, "ana").carry).toBe("mug");
});

const cabinTable: LifeSurface = {
  id: "10-table",
  room: 10,
  kind: "table",
  slots: [[-5.0, -1.5, 0.9]],
  approach: [-5.046, -1.566],
  seats: [],
};
const placeOf = (watch: Watch, id: string) => watch.itemPlaces().filter((p) => p.item.id === id);

test("give: the cup goes from hand to hand beside the receiver, never through a surface or twice", () => {
  const holding = "mug-ana";
  const before = snapshot(
    [
      person("ana", { activity: "help", holding, step: step({ kind: "give", with: "captain", item: holding }) }),
      person("captain", { activity: "rest", step: step({ kind: "use", seat: "break", surface: "01-pilot-table" }) }),
    ],
    [mug({ at: { person: "ana" } })],
  );
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, before);
  watch.advance(90, "idle", undefined, roster, before);
  const giver = pose(watch, "ana");
  const taker = pose(watch, "captain");
  expect(taker.site).toBe("break");
  // The helper stands next to the receiver, facing them, arms out with the cup.
  expect(dist(giver, taker)).toBeLessThan(1.6);
  expect(giver.chore).toMatchObject({ kind: "give" });
  expect(placeOf(watch, holding)).toEqual([expect.objectContaining({ hand: "ana" })]);
  // The server records the hand-over: the cup is the receiver's, helper has nothing.
  const after = snapshot(
    [
      person("ana", { activity: "walk", step: step({ kind: "go" }) }),
      person("captain", { activity: "drink", holding, step: step({ kind: "use", seat: "break", surface: "01-pilot-table", item: holding }) }),
    ],
    [mug({ at: { person: "captain" } })],
  );
  const holders: string[] = [];
  for (let t = 90.2; t <= 100; t += 0.2) {
    watch.advance(t, "idle", undefined, roster, t === 90.2 ? after : after);
    const places = placeOf(watch, holding);
    expect(places).toHaveLength(1);
    expect(places[0]).toHaveProperty("hand");
    holders.push((places[0] as { hand: string }).hand);
  }
  expect(holders.at(-1)).toBe("captain");
  // One switch, from the helper to the receiver, and no way back.
  expect(holders.filter((h, i) => i > 0 && h !== holders[i - 1])).toHaveLength(holders[0] === "captain" ? 0 : 1);
});

test("give: a helper whose step already ended still delivers the cup before letting go", () => {
  const holding = "mug-ana";
  const given = snapshot(
    [
      person("ana", { activity: "walk", step: step({ kind: "go" }) }),
      person("captain", { activity: "drink", holding, step: step({ kind: "use", seat: "break", surface: "01-pilot-table", item: holding }) }),
    ],
    [mug({ at: { person: "captain" } })],
  );
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, given);
  watch.advance(60, "idle", undefined, roster, given);
  // Whoever drew the cup, it is only ever in one hand, and it ends with the receiver.
  const places = placeOf(watch, holding);
  expect(places).toHaveLength(1);
  expect(places[0]).toMatchObject({ hand: "captain" });
});

test("evacuate: figures head for the safe room by the server step, hands unchanged, no chores, and faster", () => {
  const alarm = { id: 7, rooms: [1], safe: 10, reason: "fire", by: "captain" };
  const settled = {
    ...snapshot(
      [person("ana", { activity: "rest", holding: "mug-ana", step: step({ kind: "use", surface: "01-counter" }) })],
      [mug({ at: { person: "ana" } })],
    ),
    surfaces: [counter, sink, pilotTable, cabinTable],
  };
  const leave = (activity: LifePerson["activity"], extra: Partial<LifeSnapshot> = {}) => ({
    ...settled,
    people: [person("ana", { activity, holding: "mug-ana", step: step({ kind: "go", room: 10, surface: "10-table" }) })],
    ...extra,
  });
  const fast = new Watch(ids, plain);
  const slow = new Watch(ids, plain);
  for (const watch of [fast, slow]) {
    watch.advance(0, "idle", undefined, roster, settled);
    watch.advance(40, "idle", undefined, roster, settled);
  }
  fast.advance(40.1, "idle", undefined, roster, leave("evacuate", { alarm }));
  slow.advance(40.1, "idle", undefined, roster, leave("walk"));
  fast.advance(46, "idle", undefined, roster, leave("evacuate", { alarm }));
  slow.advance(46, "idle", undefined, roster, leave("walk"));
  const target = { x: -5.046, z: 1.566 };
  const a = pose(fast, "ana");
  const b = pose(slow, "ana");
  expect(a.lifeDriven).toBe(true);
  expect(a.chore).toBeUndefined();
  expect(a.carry).toBe("mug");
  expect(placeOf(fast, "mug-ana")).toEqual([expect.objectContaining({ hand: "ana" })]);
  expect(dist(a, target)).toBeLessThan(dist(b, target) - 1);
});

test("evacuate: opening mid-evacuation places people by their steps, nobody walks from an old place", () => {
  const alarm = { id: 7, rooms: [1], safe: 10, reason: "fire", by: "captain" };
  const life = {
    ...snapshot(
      [
        person("ana", { activity: "evacuate", step: step({ kind: "go", room: 10, surface: "10-table" }) }),
        person("captain", { activity: "evacuate", step: step({ kind: "go", room: 10 }) }),
      ],
      [],
    ),
    surfaces: [counter, sink, pilotTable, cabinTable],
    alarm,
  };
  const watch = new Watch(ids, plain);
  watch.life(life);
  watch.advance(0, "idle", undefined, roster, life);
  watch.advance(0.4, "idle", undefined, roster, life);
  for (const p of watch.poses()) {
    expect(p.room).toBe(10);
    expect(p.walk).toBeLessThanOrEqual(0);
  }
});

test("evacuate: nobody enters a room being cleared, and ordinary life resumes once the alarm lifts", () => {
  const alarm = { id: 8, rooms: [10], safe: 1, reason: "smoke", by: "captain" };
  const life = (over: Partial<LifeSnapshot>) => ({
    ...snapshot(
      [person("ana", { activity: "rest", step: step({ kind: "use", room: 10, surface: "10-table" }) })],
      [],
    ),
    surfaces: [counter, sink, pilotTable, cabinTable],
    ...over,
  });
  const watch = new Watch(ids, plain);
  const rooms: number[] = [];
  for (let t = 0; t <= 150; t += 5) {
    watch.advance(t, "idle", undefined, roster, life({ alarm }));
    rooms.push(pose(watch, "ana").room);
  }
  expect(rooms.every((room) => room !== 10)).toBe(true);
  for (let t = 155; t <= 320; t += 5) watch.advance(t, "idle", undefined, roster, life({}));
  const p = pose(watch, "ana");
  expect(p.room).toBe(10);
  expect(dist(p, { x: -5.046, z: 1.566 })).toBeLessThan(0.5);
});

const bunkSurface = (id: string, kind: LifeSurface["kind"] = "bunk"): LifeSurface => ({
  id,
  room: id.startsWith("01") ? 1 : 10,
  kind,
  slots: [[-4.595, -0.537, 1.63]],
  approach: [-4.346, -1.526],
  seats: [],
});
const sleepers = (surfaces: Record<string, string>) =>
  Object.entries(surfaces).map(([who, surface]) =>
    person(who, { activity: "sleep", step: step({ kind: "use", room: surface.startsWith("01") ? 1 : 10, surface }) }),
  );

test("a server bunk puts the sleeper on exactly that berth", () => {
  const surfaces = ["10-bunk-0", "10-bunk-1", "10-bunk-2", "10-bunk-3"];
  const expected = { "10-bunk-0": "leftLower", "10-bunk-1": "leftBed", "10-bunk-2": "rightLower", "10-bunk-3": "rightBed" };
  for (const id of surfaces) {
    const life = { ...snapshot(sleepers({ ana: id })), surfaces: [counter, sink, pilotTable, bunkSurface(id)] };
    const watch = run(plain, life, 200);
    expect(pose(watch, "ana").site).toBe(expected[id as keyof typeof expected]);
  }
});

test("sleepers on the shared mat surface take different mats and keep them", () => {
  const both = { ...snapshot(sleepers({ ana: "01-mat", captain: "01-mat" })), surfaces: [counter, sink, pilotTable, bunkSurface("01-mat")] };
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, both);
  watch.advance(150, "idle", undefined, roster, both);
  const mats = ["spare", "spareMid", "spareTop", "spareBow"];
  const a = pose(watch, "ana").site;
  const c = pose(watch, "captain").site;
  expect(mats).toContain(a);
  expect(mats).toContain(c);
  expect(a).not.toBe(c);
  // One of them wakes up and does something else: the other does not move.
  const one = {
    ...both,
    people: [both.people[0]!, person("captain", { activity: "rest", step: step({ kind: "go" }) })],
  };
  watch.advance(300, "idle", undefined, roster, one);
  expect(pose(watch, "ana").site).toBe(a);
});

test("without a server berth the old role table still picks the bed", () => {
  const life = snapshot(sleepers({ ana: "01-sink" }));
  const watch = run(plain, life, 200);
  expect(sleeping(pose(watch, "ana").site)).toBe(true);
});

test("the folded plaid is put away while someone lies on its bunk, and comes back after", () => {
  const surface = (id: string): LifeSurface => ({ ...bunkSurface(id), slots: [[-4.595, -0.537, 0.746]] });
  const plaid = (): LifeItem => ({
    id: "plaid-0",
    kind: "blanket",
    home: "10-bunk-2",
    state: "clean",
    at: { surface: "10-bunk-2", slot: 0 },
  });
  const base = (people: LifePerson[]) => ({
    ...snapshot(people, [plaid()]),
    surfaces: [counter, sink, pilotTable, surface("10-bunk-2")],
  });
  const solo = new Set(["ana"]);
  const asleep = base(sleepers({ ana: "10-bunk-2" }));
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, solo, base([]));
  expect(placeOf(watch, "plaid-0")).toHaveLength(1);
  watch.advance(200, "idle", undefined, solo, asleep);
  expect(pose(watch, "ana").site).toBe("rightLower");
  expect(placeOf(watch, "plaid-0")).toHaveLength(0);
  // Wakes up and leaves: after the walk the plaid is back on the duvet.
  const awake = base([person("ana", { activity: "rest", step: step({ kind: "go", room: 1 }) })]);
  watch.advance(260, "idle", undefined, solo, awake);
  watch.advance(380, "idle", undefined, solo, awake);
  expect(pose(watch, "ana").site).not.toBe("rightLower");
  expect(placeOf(watch, "plaid-0")).toEqual([expect.objectContaining({ at: expect.objectContaining({ y: 0.746 }) })]);
});

// The page hung on this: a waking time left in the past was a moment the frame stepped towards for ever.
test("a sleeper the server keeps in bed past their waking time does not hold the frame", () => {
  const life = snapshot([person("ana", { activity: "sleep" })]);
  const watch = new Watch(ids, plain);
  // Two ship days, a frame every ten minutes of the simulation: the night of the timetable is among them.
  for (let time = 0; time <= 2 * 14_400; time += 600) watch.advance(time, "idle", undefined, roster, life);
  expect(sleeping(pose(watch, "ana").site)).toBe(true);
});

test("a slow frame still walks; after a gap nobody watched everyone is already there", () => {
  const rest = snapshot([person("ana", { activity: "rest", step: step({ kind: "use", seat: "break" }) })]);
  const wash = snapshot([person("ana", { activity: "wash", step: step({ kind: "wash", surface: "01-sink" }) })]);
  const watch = new Watch(ids, plain);
  watch.advance(0, "idle", undefined, roster, rest);
  watch.advance(0.1, "idle", undefined, roster, wash);
  watch.advance(2.1, "idle", undefined, roster, wash);
  expect(pose(watch, "ana").walk).toBeGreaterThan(0);
  watch.advance(70, "idle", undefined, roster, rest);
  expect(pose(watch, "ana")).toMatchObject({ site: "break", walk: 0, settled: 1 });
});

// Somebody waiting at a blocked aisle is retried eight times a second: replayed over hours, the page stood still.
test("a return after hours does not replay them, even with somebody stuck in the aisle", () => {
  const cabin: Layout = { starter01: true, rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }], links: [] };
  const crew = new Set(["mira", "a", "b", "c", "d", "e", "captain"]);
  const watch = new Watch(new Set([1]), cabin);
  watch.advance(0, "idle", undefined, crew);
  watch.command("captain", { type: "move", x: 1.7, z: 1.3 });
  watch.advance(2, "idle", undefined, crew);
  watch.command("c", { type: "sit", seat: "helm" });
  for (let t = 4; t <= 44; t += 5) watch.advance(t, "idle", undefined, crew);
  expect(watch.report("ru").map((p) => p.action)).toContain("Ждёт у прохода");
  const began = performance.now();
  watch.advance(44 + 5 * 3600, "idle", undefined, crew);
  // Placing anew takes milliseconds, the replay took ten seconds: the bound leaves a busy runner room.
  expect(performance.now() - began).toBeLessThan(1000);
});
