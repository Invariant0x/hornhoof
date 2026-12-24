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
  expect(watch.report("en")[0]).toMatchObject({
    room: "Living Quarters",
    action: "Waiting for orders",
  });
  expect(watch.report("ru")[0]).toMatchObject({ room: "Жилой блок", action: "Ждёт приказа" });
  expect(watch.report("pt-BR")[0]).toMatchObject({
    room: "Bloco Residencial",
    action: "Aguardando ordens",
  });
});

const galley = { id: 11, x: 4.79, y: 13.21, w: 7.18, d: 4.95 };
const mess = { id: 12, x: -2.975, y: 13.21, w: 7.18, d: 4.95 };
const guests = (n: number) => Array.from({ length: n }, (_, i) => "agent-" + i);

test("room priority wins over extra chairs and guests stand in the chosen room", () => {
  const candidates = [
    { room: hall, start: [-1.741, -0.551], end: [-11.035, 2.63] },
    { room: mess, start: [0.884, 0.19], end: [-2.7, 10.735] },
    { room: galley, start: [2.627, -4.64], end: [4.79, 10.735] },
  ] as const;
  for (let i = 0; i < candidates.length; i++) {
    const deck = candidates.slice(i);
    const destination = deck[0]!.room.id;
    const roster = new Set(guests(10));
    const watch = new Watch(new Set([1, ...deck.map((c) => c.room.id)]), {
      rooms: [pilot, ...deck.map((c) => c.room)],
      links: deck.map(({ room, start, end }) => ({
        a: 1,
        b: room.id,
        custom: true,
        start: [...start],
        end: [...end],
      })),
    });
    const tick = (t: number) => watch.advance(t, "work", roster, roster);
    tick(0);
    expect(watch.gather([...roster]).waiting).toEqual([]);
    tick(125);
    const joined = watch.poses().filter((p) => p.meeting && p.room === destination);
    expect(joined, "room " + destination).toHaveLength(roster.size);
    expect(new Set(joined.map((p) => p.site)).size).toBe(roster.size);
    if (destination === 3)
      expect(joined.filter((p) => p.site.startsWith("council"))).toHaveLength(9);
  }
});

test("an unreachable hall cannot divert a meeting from the connected mess", () => {
  const roster = new Set(guests(5));
  const watch = new Watch(new Set([1, 3, 12]), {
    rooms: [pilot, hall, mess],
    links: [{ a: 1, b: 12, custom: true, start: [0.884, 0.19], end: [-2.7, 10.735] }],
  });
  watch.advance(0, "work", roster, roster);
  expect(watch.gather([...roster]).waiting).toEqual([]);
  watch.advance(75, "work", roster, roster);
  expect(watch.poses().every((p) => p.room === 12 && p.meeting)).toBe(true);
});

test("an invitation temporarily borrows seven agents from the directory and restores those still aboard", () => {
  const watch = new Watch(new Set([1]), { rooms: [pilot], links: [], starter01: true });
  const roster = new Set(guests(24)),
    invited = guests(24).slice(-7);
  const tick = (t: number) => watch.advance(t, "idle", undefined, roster);
  tick(0);
  tick(30);
  const visible = () => watch.poses().map((p) => p.id);
  const original = visible();
  expect(original.every((id) => !invited.includes(id))).toBe(true);
  expect(watch.gather([...invited, invited[0]!, "unknown"])).toEqual({
    joined: invited,
    waiting: ["unknown"],
  });
  tick(90);
  expect(visible()).toHaveLength(10);
  expect(
    new Set(
      watch
        .poses()
        .filter((p) => p.meeting)
        .map((p) => p.id),
    ),
  ).toEqual(new Set(invited));
  watch.gather([]);
  tick(150);
  expect(visible()).toEqual(original);
  expect(watch.poses().some((p) => p.meeting)).toBe(false);

  const larger = guests(24).slice(10);
  expect(watch.gather(larger)).toEqual({ joined: larger.slice(0, 10), waiting: larger.slice(10) });
  roster.delete(original[2]!);
  tick(180);
  watch.gather([]);
  tick(240);
  expect(visible()).not.toContain(original[2]);
  expect(visible()).toHaveLength(10);
  expect(watch.waiting()).toHaveLength(13);
});
