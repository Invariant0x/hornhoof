import { test, expect } from "vitest";
import { Watch } from "../ui/web/watch";

const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
const hall = { id: 3, x: -16.45, y: 1.92, w: 10.83, d: 12.48 };
const active = new Set(["captain", "mira", "staff-1", "staff-2", "staff-3", "staff-4"]);

test("meetings and a single patrol borrow an actor without changing their normal assignment", () => {
  const watch = new Watch(new Set([1, 3]), {
    rooms: [pilot, hall],
    links: [{ a: 1, b: 3, custom: true, start: [-1.741, -0.551], end: [-11.035, 2.63] }],
  });
  const tick = (at: number) => watch.advance(at, "work", active, active);
  tick(0);
  const invited = watch.gather([...active, "absent"]);
  expect(invited.waiting).toEqual(["absent"]);
  expect(invited.joined).toHaveLength(6);
  expect(watch.patrol("mira")).toBe(false);
  tick(120);
  expect(watch.report().every((p) => p.action === "In a meeting" && !p.working)).toBe(true);
  expect(new Set(watch.poses().map((p) => p.site)).size).toEqual(6);
  expect(watch.command("staff-4", { type: "resume" })).toBe(true);
  tick(170);
  expect(watch.report().filter((p) => p.action === "In a meeting")).toHaveLength(5);
  watch.gather([]);
  tick(270);
  expect(watch.report().every((p) => p.working)).toBe(true);
  expect(watch.patrol("mira")).toBe(true);
  tick(272);
  expect(watch.report().find((p) => p.id === "mira")?.action).toBe("Patrolling the ship");
  tick(440);
  expect(watch.report().every((p) => p.working)).toBe(true);
});
test("standing room near a shared table stays available on a one-room deck", () => {
  const watch = new Watch(new Set([1]), { rooms: [pilot], links: [] });
  watch.advance(0, "work", active, active);
  expect(watch.gather([...active]).joined).toHaveLength(6);
  watch.advance(110, "work", active, active);
  expect(watch.report().every((p) => p.action === "In a meeting")).toBe(true);
});

test("switching language reuses a live character without retaining the layout's translated name", () => {
  const watch = new Watch(new Set([1, 10]), {
    rooms: [pilot, { id: 10, name: "Living Quarters", x: -5.28, y: -2.47, w: 7.08, d: 5.31 }],
    links: [{ a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true }],
  });
  const roster = new Set(["mira"]);
  watch.advance(0, "work", roster, roster);
  expect(watch.command("mira", { type: "move", x: -3.31, z: 2.2 })).toBe(true);
  watch.advance(32, "work", roster, roster);
  expect(watch.report("en")[0]).toMatchObject({ room: "Living Quarters", action: "Waiting for orders" });
  expect(watch.report("ru")[0]).toMatchObject({ room: "Жилой блок", action: "Ждёт приказа" });
  expect(watch.report("pt-BR")[0]).toMatchObject({
    room: "Bloco Residencial",
    action: "Aguardando ordens",
  });
});
