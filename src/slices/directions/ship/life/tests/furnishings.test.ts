import { expect, test } from "vitest";
import type { FurnitureMove } from "@contract";
import { Routes, type Layout } from "../ui/web/routes";
import { Watch } from "../ui/web/watch";

const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
const quarters = { id: 10, x: -5.2805, y: -2.47, w: 7.079, d: 5.31 };
const links: Layout["links"] = [
  { a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true },
];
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
const stored: FurnitureMove = {
  code: 3,
  hidden: true,
  room: 10,
  x: -5.063,
  y: -3.31,
  turn: 0,
  source: {
    code: 3,
    key: "berth-table",
    room: 10,
    gate: 140,
    pivot: [-5.063, -3.31],
    bounds: [-6.5335, -4.388, -3.7865, -1.887],
    seats: ["cup", "cupSouth", "cupEast", "cupWest"],
  },
};
test("the table and stools change rooms as one piece and release their original footprint", () => {
  const changes = { rooms: [pilot, quarters], links, furniture: [stored, table] };
  const ids = new Set([1, 10]),
    routes = new Routes(ids, changes);
  const from = routes.get(routes.closest(4.747, 2.505)!);
  expect(Math.hypot(from.x - 4.747, from.z - 2.505)).toBeLessThan(0.08);
  const to = routes.get(routes.closest(-5.063, 3.31)!);
  expect(Math.hypot(to.x + 5.063, to.z - 3.31)).toBeGreaterThan(0.42);
  const chair = routes.seats.get("tea")!;
  expect(chair.room).toBe(10);
  expect(chair.x).toBeCloseTo(-5.177, 4);
  expect(chair.z).toBeCloseTo(2.531, 4);
  expect(chair.angle).toBeCloseTo(1.5 * Math.PI);
  expect(routes.path("helm", "tea").map((p) => p.id)).toContain("gate10");
  const watch = new Watch(ids, changes),
    roster = new Set(["captain"]);
  watch.advance(0, "idle", undefined, roster);
  expect(watch.command("captain", { type: "sit", seat: "cup" })).toBe(false);
  expect(watch.command("captain", { type: "sit", seat: "tea" })).toBe(true);
  watch.advance(34, "idle", undefined, roster);
  expect(watch.poses()[0]).toMatchObject({ room: 10, site: "tea", settled: 1 });
  expect(watch.seats().find((s) => s.id === "tea")?.occupiedBy).toBe("captain");
});
test("hidden pilot seat leaves the captain on the open floor, without a false chair reservation", () => {
  const hidden: FurnitureMove = {
    code: 1,
    hidden: true,
    room: 1,
    x: 7.109,
    y: -2.298,
    turn: 0,
    source: {
      code: 1,
      key: "pilot-seat",
      room: 1,
      gate: 0,
      pivot: [7.109, -2.298],
      bounds: [6.5735, -2.788, 7.51445, -1.808],
      seats: ["helm"],
    },
  };
  const watch = new Watch(new Set([1]), { rooms: [pilot], links: [], furniture: [hidden] });
  watch.advance(0, "idle", undefined, new Set(["captain"]));
  expect(watch.command("captain", { type: "sit", seat: "helm" })).toBe(false);
  expect(watch.poses()[0]?.site).not.toBe("helm");
  expect(watch.seats().map((s) => s.id)).not.toContain("helm");
});
