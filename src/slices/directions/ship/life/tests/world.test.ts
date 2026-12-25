import * as T from "three";
import { expect, test, vi } from "vitest";
import { Routes, type Layout } from "../ui/web/routes";
import { starterSeats, starterStops, starterBunk } from "../ui/web/starter01";
import catalog from "../../routines/contract/places.json";
import { costume, crew, go, own, person, place, thing, world } from "./world";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

const roster = new Set(["ada"]);

test("people stand where the world says, walk between two snapshots and arrive on time", () => {
  const team = crew();
  const walk = world([person("ada", 6, 2.37, { step: go(1, 2.37, 5) })]);
  team.advance(100, roster, {}, walk);
  const actor = team.actors.get("ada")!;
  expect(actor.position.x).toBeCloseTo(6);
  let last = actor.position.x;
  for (let t = 0.1; t <= 5; t += 0.1) {
    team.advance(100 + t, roster, {}, walk);
    expect(actor.position.x).toBeLessThanOrEqual(last + 1e-6);
    expect(last - actor.position.x).toBeLessThan(0.3);
    last = actor.position.x;
  }
  team.advance(160, roster, {}, walk);
  expect(actor.position.x).toBeCloseTo(1);
});

test("a viewer who returns and a second screen see the same place at once", () => {
  const late = world([person("ada", 6, 2.37, { step: go(1, 2.37, 5) })], { seconds: 3 });
  const [first, second] = [crew(), crew()];
  first.advance(0, roster, {}, late);
  second.advance(500, roster, {}, late);
  const x = first.actors.get("ada")!.position.x;
  expect(x).toBeGreaterThan(1.5);
  expect(x).toBeLessThan(4);
  expect(second.actors.get("ada")!.position.x).toBeCloseTo(x);
});

test("while the ship is paused everybody stands", () => {
  const team = crew();
  const paused = world([person("ada", 6, 2.37, { step: go(1, 2.37, 5) })], { seconds: 2, paused: true });
  team.advance(10, roster, {}, paused);
  const x = team.actors.get("ada")!.position.x;
  team.advance(14, roster, {}, paused);
  expect(team.actors.get("ada")!.position.x).toBe(x);
});

test("only the host's crew is drawn, and the caption is their own words with the task", () => {
  const team = crew();
  const snapshot = world([
    person("ada", 6, 2.37, { doing: "reading the log", work: { id: "7", title: "Audit" } }),
    person("stranger", 3, 2.37),
  ]);
  team.advance(0, roster, { ada: { name: "Ada" } }, snapshot);
  expect([...team.actors.keys()]).toEqual(["ada"]);
  expect(team.report("en")).toEqual([
    { id: "ada", name: "Ada", room: "Pilot cabin", action: "reading the log · Audit", working: true, level: undefined },
  ]);
  team.advance(1, roster, {}, undefined);
  expect(team.actors.size).toBe(0);
});

function lowest(actor: T.Group) {
  actor.updateMatrixWorld(true);
  const mesh = costume(actor),
    pos = mesh.geometry.getAttribute("position"),
    point = new T.Vector3();
  let floor = Infinity,
    top = -Infinity;
  for (let i = 0; i < pos.count; i += 3) {
    mesh.applyBoneTransform(i, point.fromBufferAttribute(pos, i)).applyMatrix4(mesh.matrixWorld);
    floor = Math.min(floor, point.y);
    top = Math.max(top, point.y);
  }
  return { floor, top };
}

test.each(["stand", "lean", "crouch", "sit", "sit-floor", "lie", "lie-floor"])(
  "without furniture the pose %s rests on the deck",
  (pose) => {
    const team = crew();
    team.advance(0, roster, {}, world([person("ada", 4, 2.37, { pose })]));
    const { floor, top } = lowest(team.actors.get("ada")!);
    expect(floor).toBeGreaterThan(-0.08);
    expect(floor).toBeLessThan(0.14);
    const height = { "lie": 0.6, "lie-floor": 0.6, "sit": 1.45, "sit-floor": 1.45, crouch: 1.6 }[pose] ?? 2;
    expect(top).toBeLessThan(height);
  },
);

test("a seat of the cabin takes the pelvis onto its cushion, and the pose step gets there gradually", () => {
  const stool = starterSeats.find((s) => s.id === "tea")!;
  const at = starterStops.tea;
  const snapshot = world(
    [person("ada", at.x, at.z, { pose: "sit", place: "stool", step: { kind: "pose", since: 0, until: 4 } })],
    { places: [place("stool", "seat", stool.x, stool.z, stool.y, { approach: own(at.x, at.z), facing: stool.angle })] },
  );
  const team = crew();
  const pelvis = () => {
    const actor = team.actors.get("ada")!;
    actor.updateMatrixWorld(true);
    return actor.getObjectByName("pelvis")!.getWorldPosition(new T.Vector3());
  };
  team.advance(0, roster, {}, snapshot);
  expect(pelvis().y).toBeGreaterThan(0.85);
  team.advance(5, roster, {}, snapshot);
  expect(pelvis().y).toBeCloseTo(stool.hip * team.actors.get("ada")!.scale.y - stool.y * (team.actors.get("ada")!.scale.y - 1), 1);
  expect(pelvis().x).toBeCloseTo(stool.x, 1);
  expect(team.seats()).toMatchObject([{ id: "stool", occupiedBy: "ada" }]);
});

test("a sleeper lies on the berth under its quilt", () => {
  const snapshot = world([person("ada", starterStops.starterBunk.x, starterStops.starterBunk.z, { pose: "lie", place: "bunk" })], {
    places: [place("bunk", "bed", starterBunk.x, starterBunk.z, starterBunk.y, { approach: own(starterStops.starterBunk.x, starterStops.starterBunk.z) })],
  });
  const team = crew();
  team.advance(0, roster, {}, snapshot);
  const actor = team.actors.get("ada")!;
  actor.updateMatrixWorld(true);
  const head = actor.getObjectByName("head")!.getWorldPosition(new T.Vector3());
  expect(head.y).toBeGreaterThan(starterBunk.y);
  expect(head.y).toBeLessThan(starterBunk.y + 0.35);
});

test("things lie in their slots, hide in closed storage and follow the hand", () => {
  const team = crew();
  const snapshot = world([person("ada", 4, 2.37, { holding: "cup" })], {
    places: [
      place("table", "surface", 2, 1, 0.74, { slots: [own(2.1, 1).concat(0.74) as [number, number, number]] }),
      place("locker", "storage", 3, 1, 0.45),
    ],
    things: [
      thing("cup", "mug", { person: "ada" }),
      thing("book", "book", { place: "table", slot: 0 }),
      thing("plate", "plate", { place: "locker", slot: 0 }),
    ],
  });
  team.advance(0, roster, {}, snapshot);
  const items = team.items();
  expect(items.drawn.sort()).toEqual(["book", "cup"]);
  expect(items.group("book")!.position.toArray()).toEqual([2.1, 0.74, 1]);
  expect(items.group("cup")!.position.distanceTo(team.actors.get("ada")!.position)).toBeLessThan(1.4);
});

test("the way goes round the furniture, the same on every screen", () => {
  const layout: Layout = { starter01: true, rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }], links: [] };
  const from = { room: 1, ...starterStops.helm },
    to = { room: 1, ...starterStops.starterBunk };
  const first = new Routes(new Set([1]), layout),
    second = new Routes(new Set([1]), layout);
  second.way(to, from);
  const path = first.way(from, to);
  expect(second.way(from, to)).toEqual(path);
  expect(path[0]).toMatchObject({ x: from.x, z: from.z });
  expect(path.at(-1)).toMatchObject({ x: to.x, z: to.z });
  // The pilot chair stands between the helm side and the stool: never walk through it.
  for (let i = 1; i < path.length; i++)
    for (let k = 0; k <= 20; k++) {
      const x = path[i - 1]!.x + ((path[i]!.x - path[i - 1]!.x) * k) / 20;
      const z = path[i - 1]!.z + ((path[i]!.z - path[i - 1]!.z) * k) / 20;
      expect(Math.abs(z - 2.37) < 0.4 && x > 7.4 && x < 8.2).toBe(false);
    }
});

test("a way between compartments goes through their doorway", () => {
  const layout: Layout = {
    rooms: [
      { id: 1, x: 4.2045, y: -2.37, w: 11.22, d: 4.54 },
      { id: 10, x: -5.28, y: -2.47, w: 7.08, d: 5.31 },
    ],
    links: [{ a: 1, b: 10, builtIn: true, start: [-1.741, -0.551], end: [-1.741, -0.551] }],
  };
  const path = new Routes(new Set([1, 10]), layout).way({ room: 1, x: 4.3, z: 1.55 }, { room: 10, x: -4.3, z: 1.5 });
  expect(path.some((p) => p.id === "gate10")).toBe(true);
});

test("a wardrobe these figures do not know still dresses the person", () => {
  const team = crew();
  const biography = { wardrobeStyle: "gala" } as never;
  team.advance(0, roster, {}, world([person("ada", 4, 2.37, { biography })]));
  expect(team.actors.size).toBe(1);
});

test("the places of the one-compartment ship are the seats and the bunk of its drawn cabin", () => {
  const alone = catalog.places.filter((p) => p.room === 1 && "alone" in p && p.alone);
  const seats = alone.filter((p) => p.kind === "seat");
  expect(seats.map((p) => p.id)).toEqual(starterSeats.map((s) => s.id));
  for (const [i, seat] of starterSeats.entries()) {
    const [x, y, height] = seats[i]!.at as [number, number, number];
    expect(Math.hypot(x - seat.x, -y - seat.z, height - seat.y)).toBeLessThan(0.01);
  }
  const [x, y, height] = alone.find((p) => p.kind === "bed")!.at as [number, number, number];
  expect(Math.hypot(x - starterBunk.x, -y - starterBunk.z, height - starterBunk.y)).toBeLessThan(0.01);
});
