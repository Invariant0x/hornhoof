import { expect, test } from "vitest";
import { Routes, type Layout } from "../ui/web/routes";
import { Watch } from "../ui/web/watch";

const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
const quarters = { x: -5.28, y: -2.47, w: 7.08, d: 5.31 };

test("flush 01–10 docking rotates the aisle and post but does not move the pilot's exit", () => {
  const layout: Layout = {
    rooms: [pilot, { id: 10, source: quarters, turn: 1, x: 4.546, y: -8.179, w: 5.31, d: 7.08 }],
    links: [{ a: 1, b: 10, custom: true, start: [2.627, -4.64], end: [2.627, -4.64] }],
  };
  const ids = new Set([1, 10]);
  const routes = new Routes(ids, layout);
  const path = routes.path("tech", "rightLower");
  expect(path.map((p) => p.id)).toContain("port2");
  expect(path.filter((p) => p.x === 2.627 && p.z === 4.64).map((p) => p.id)).toEqual(["1-10", "10-1"]);
  const target = routes.get("pantry");
  expect(target.x).toBeCloseTo(4.272);
  expect(target.z).toBeCloseTo(6.21);
  expect(routes.closest(2.627, 4.64)).toBeDefined();
  const watch = new Watch(ids, layout);
  const onDuty = new Set(["tech"]);
  watch.advance(0, "work", onDuty, onDuty);
  watch.advance(0, "idle", undefined, onDuty);
  let prior = { ...watch.poses()[0]! },
    stride = 0;
  for (let tick = 1; tick <= 300; tick++) {
    watch.advance(tick / 10, "idle", undefined, onDuty);
    const state = watch.poses()[0]!;
    stride = Math.max(stride, Math.hypot(state.x - prior.x, state.z - prior.z));
    prior = { ...state };
  }
  expect(stride).toBeLessThan(0.13);
  expect(prior).toMatchObject({ room: 10, site: "rightLower", task: "Спит на койке" });
});

test("01–ordinary room–13 enters via the rotated western door without a phantom spine", () => {
  const layout: Layout = {
    rooms: [
      pilot,
      // An inactive room in this area must not capture projected move commands.
      { id: 20, x: 0, y: 4.997, w: 7.18, d: 4.95 },
      {
        id: 5,
        source: { x: -2.975, y: -9.37, w: 7.18, d: 4.95 },
        turn: 1,
        x: 0.884,
        y: 4.997,
        w: 4.95,
        d: 7.18,
      },
      {
        id: 13,
        source: { x: 5.5515, y: 5.065, w: 6.103, d: 4.342 },
        turn: 1,
        x: -0.121,
        y: 14.9385,
        w: 4.342,
        d: 6.103,
      },
    ],
    links: [
      { a: 1, b: 5, custom: true, start: [0.884, 0.19], end: [0.884, 1.407] },
      { a: 5, b: 13, custom: true, start: [0.884, 8.587], end: [0.884, 11.887] },
    ],
  };
  const ids = new Set([1, 5, 13]),
    routes = new Routes(ids, layout);
  expect(routes.has("junction")).toBe(false);
  expect(routes.get(routes.closest(0.884, -4.997)!).room).toBe(5);
  const path = routes.path("helm", "garden");
  expect(path.map((p) => p.id).slice(-7)).toEqual([
    "5-1",
    "room5",
    "5-13",
    "13-5",
    "grow",
    "rack",
    "garden",
  ]);
  expect(path.at(-1)?.x).toBeCloseTo(0.324);
  expect(path.at(-1)?.z).toBeCloseTo(-13.607);
  const watch = new Watch(ids, layout);
  watch.advance(0);
  expect(watch.command("mira", { type: "post", roomId: 13 })).toBe(true);
  watch.advance(42);
  expect(watch.poses()[0]).toMatchObject({ room: 13, working: true });
});

test("a reversed 10 connects its two real doors to 01 and a translated 17", () => {
  const layout: Layout = {
    rooms: [
      pilot,
      { id: 10, source: quarters, turn: 2, x: -6.281, y: -0.581, w: 7.08, d: 5.31 },
      {
        id: 17,
        source: { x: -3.815, y: 7.326, w: 6.5, d: 4.214 },
        turn: 0,
        x: -16.08,
        y: -1.291,
        w: 6.5,
        d: 4.214,
      },
    ],
    links: [
      { a: 1, b: 10, custom: true, start: [-1.741, -0.551], end: [-2.741, -0.551] },
      { a: 10, b: 17, custom: true, start: [-9.82, -2.5], end: [-12.82, -2.5] },
    ],
  };
  const routes = new Routes(new Set([1, 10, 17]), layout);
  const path = routes.path("helm", "engineer");
  expect(
    path.filter((p) => p.id.includes("-") || p.id === "books" || p.id === "sink").map((p) => p.id),
  ).toEqual(["1-10", "10-1", "10-1-landing", "books", "sink", "10-17", "17-10"]);
  expect(routes.has("junction")).toBe(false);
  expect(path.at(-1)?.x).toBeCloseTo(-14.89);
  expect(path.at(-1)?.z).toBeCloseTo(1.627);
});

test("a room with two incoming links still has a route after either bridge is removed", () => {
  const room = (id: number, x: number, y: number) => ({ id, x, y, w: 7.18, d: 4.95 });
  const rooms = [pilot, room(2, 4.79, -9.37), room(5, -2.975, -9.37), room(7, -6.3, -2.47)];
  const links: Layout["links"] = [
    { a: 1, b: 2, custom: true, start: [2.627, -4.64], end: [2.627, -6.895] },
    { a: 1, b: 7, custom: true, start: [-1.741, -0.551], end: [-2.71, -0.551] },
    { a: 7, b: 5, custom: true, start: [-4.8, -4.945], end: [-4.8, -6.895] },
    { a: 2, b: 5, custom: true, start: [1.2, -9.37], end: [0.615, -9.37] },
  ];
  for (const removed of [0, 2, 7]) {
    const graph = new Routes(new Set([1, 2, 5, 7]), {
      rooms,
      links: links.filter((link) => link.a !== removed),
    });
    const forward = graph.path("helm", "room5");
    expect(forward.at(-1)?.room).toBe(5);
    expect(graph.path("room5", "tech").at(-1)?.room).toBe(1);
    if (removed) expect(forward.map((n) => n.room)).not.toContain(removed);
  }
});

test("six passengers reserve separate council chairs, stand back up and resume their tasks", () => {
  const hall = { id: 3, x: -16.45, y: 1.92, w: 10.83, d: 12.48 };
  const watch = new Watch(new Set([1, 3]), {
    rooms: [pilot, hall],
    links: [{ a: 1, b: 3, custom: true, start: [-1.741, -0.551], end: [-11.035, 2.63] }],
  });
  const crew = ["mira", "tech", "diner", "cook", "botanist", "engineer"],
    ids = new Set(crew);
  watch.advance(0, "work", ids, ids);
  expect(watch.seats().filter((c) => c.id.startsWith("council"))).toHaveLength(9);
  for (const [slot, id] of crew.entries()) {
    expect(watch.command(id, { type: "sit", seat: "council" + slot })).toBe(true);
  }
  expect(watch.command("tech", { type: "sit", seat: "council0" })).toBe(false);
  expect(watch.seats().find((c) => c.id === "council1")?.occupiedBy).toBe("tech");
  watch.advance(90, "work", ids, ids);
  expect(
    watch
      .poses()
      .every((p) => p.site === "council" + crew.indexOf(p.role) && p.settled === 1 && !p.working),
  ).toBe(true);
  expect(watch.command("tech", { type: "resume" })).toBe(true);
  watch.advance(141, "work", ids, ids);
  expect(watch.poses().find((p) => p.role === "tech")?.working).toBe(true);
  expect(watch.seats().find((c) => c.id === "council1")?.occupiedBy).toBeUndefined();
});

test("manual moves reach free deck away from an aisle and do not stand inside a dining table", () => {
  const watch = new Watch(new Set([1]), { rooms: [pilot], links: [] });
  watch.advance(0);
  expect(watch.command("tech", { type: "move", x: -0.73, z: 3.45 })).toBe(true);
  watch.advance(20);
  const actor = watch.poses().find((p) => p.role === "tech")!;
  expect(Math.hypot(actor.x + 0.73, actor.z - 3.45)).toBeLessThan(0.08);
  expect(watch.command("tech", { type: "move", x: 4.747, z: 2.505 })).toBe(true);
  watch.advance(40);
  expect(Math.hypot(actor.x - 4.747, actor.z - 2.505)).toBeGreaterThan(0.55);
});
