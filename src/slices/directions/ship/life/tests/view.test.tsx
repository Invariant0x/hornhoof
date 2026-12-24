import { expect, test } from "vitest";
import { Watch, shipClock } from "../ui/web/watch";
import { routine } from "../ui/web/rhythm";
import { Routes, type Layout } from "../ui/web/routes";
const plan: Layout = {
  rooms: [
    { id: 1, x: 3.87, y: -2.37, w: 11.22, d: 4.54 },
    { id: 10, x: -5.28, y: -2.47, w: 7.08, d: 5.31 },
  ],
  links: [{ a: 1, b: 10, builtIn: true, start: [-1.741, -0.551], end: [-1.741, -0.551] }],
};

test("rests on the pilot mat without bunks and never works while offline", () => {
  const watch = new Watch(new Set([1]), plan);
  watch.advance(0, "offline");
  expect(watch.report("ru").map((p) => p.action)).toEqual(["Пьёт чай", "Спит на мате"]);
  for (let i = 10; i < 960; i += 30) {
    watch.advance(i, "offline");
    expect(watch.report("ru").some((p) => p.working)).toBe(false);
    expect(watch.report("ru")[1]?.action).toBe("Спит на мате");
  }
});
test("the berth is reached through the pressure gate and all motion uses simulation time", () => {
  const ids = new Set([1, 10]),
    route = new Routes(ids, plan),
    watch = new Watch(ids, plan);
  expect(route.path("tech", "rightBed").map((n) => n.id)).toContain("gate10");
  expect(new Routes(new Set([1]), plan).path("helm", "rightBed")).toEqual([]);
  watch.advance(0, "work");
  expect(watch.report("ru").some((s) => s.working)).toBe(true);
  watch.advance(1, "idle");
  watch.advance(3, "idle");
  const snapshot = structuredClone(watch.poses());
  watch.advance(3, "idle");
  expect(watch.poses()).toEqual(snapshot);
  watch.advance(24, "idle");
  expect(watch.report("ru").some((p) => p.action === "Спит на койке")).toBe(true);
  watch.advance(58, "work");
  expect(watch.report("ru").filter((p) => p.working).length).toBeGreaterThanOrEqual(2);
});
test("room and exit assignments complete on arrival, never on request", () => {
  const watch = new Watch(new Set([1, 10]), plan);
  watch.advance(0);
  expect(watch.command("tech", { type: "post", roomId: 44 })).toBe(false);
  expect(watch.command("tech", { type: "post", roomId: 10 })).toBe(true);
  watch.advance(22);
  expect(watch.report("ru").find((p) => p.id === "tech")).toMatchObject({
    room: "Жилой блок",
    working: true,
  });
  expect(watch.command("tech", { type: "airlock" })).toBe(true);
  expect(watch.report("ru").find((p) => p.id === "tech")?.readyToExit).toBe(false);
  watch.advance(56);
  expect(watch.report("ru").find((p) => p.id === "tech")?.readyToExit).toBe(true);
  watch.remove("tech");
  expect(watch.report("ru").map((p) => p.id)).not.toContain("tech");
  expect(watch.command("tech", { type: "resume" })).toBe(false);
});

test("one ship day takes four unpaused hours, with one continuous eight-hour sleep", () => {
  expect(shipClock(0)).toEqual({ day: 1, hour: 7, minute: 0, second: 0 });
  expect(shipClock(600)).toEqual({ day: 1, hour: 8, minute: 0, second: 0 });
  expect(shipClock(14400)).toEqual({ day: 2, hour: 7, minute: 0, second: 0 });
  const bedtime = 10650; // Tech starts his off-watch at ship time 00:45.
  const sleep = routine("tech", bedtime);
  expect(sleep).toMatchObject({ activity: "sleep", end: bedtime + 4800 });
  const watch = new Watch(new Set([1, 10]), plan);
  watch.advance(bedtime, "idle");
  watch.advance(bedtime + 4799, "idle");
  expect(watch.report("ru")[1]?.action).toBe("Спит на койке");
  watch.advance(bedtime + 4801, "idle");
  expect(watch.report("ru")[1]?.action).toBe("Встаёт");
});

test("a named task wakes only its owner, interrupts sleep, then gives the missed time back", () => {
  const watch = new Watch(new Set([1, 10]), plan);
  const members = new Set<string>();
  watch.advance(0, "work", members);
  // Watched time: a frame at least every minute, so nothing is skipped as a gap.
  let at = 0;
  const until = (time: number, duty: "work" | "offline") => {
    while (at < time) watch.advance((at = Math.min(time, at + 60)), duty, members);
  };
  const actions = () => watch.report("ru").map((p) => p.action);
  expect(actions()[1]).toBe("Спит на койке");
  members.add("tech");
  watch.advance(0, "work", members);
  expect(actions()[1]).toBe("Встаёт");
  until(420, "work");
  expect(
    watch
      .report()
      .filter((p) => p.working)
      .map((p) => p.id),
  ).toEqual(["tech"]);
  members.clear();
  watch.advance(420, "work", members);
  until(1250, "work"); // Nominal 08:45 wake time has passed.
  expect(actions()[1]).toBe("Спит на койке");
  until(1510, "offline");
  expect(actions()[1]).not.toBe("Спит на койке");
  members.add("tech");
  until(14401, "work");
  expect(watch.report("ru").find((p) => p.working)?.id).toBe("tech");
});

test("the crew directory determines who is aboard even without dedicated modules", () => {
  const all = new Set(["mira", "tech", "diner", "cook", "botanist", "engineer"]);
  const watch = new Watch(new Set([1]), plan);
  watch.advance(0, "work", all, all);
  expect(watch.report("ru").filter((p) => p.working)).toHaveLength(6);
  expect(new Set(watch.poses().map((p) => p.site)).size).toBe(6);
  expect(watch.poses().filter((p) => p.assigned)).toHaveLength(3);
  watch.advance(1, "work", all, new Set(["diner", "tech"]));
  expect(watch.report("ru").map((p) => p.id)).toEqual(["tech", "diner"]);
  watch.remove("tech");
  watch.advance(2, "work", all, all);
  expect(watch.report("ru").map((p) => p.id)).not.toContain("tech");
  watch.recruit("tech");
  watch.advance(3, "work", all, all);
  expect(watch.report("ru")).toHaveLength(6);
  const small = new Watch(new Set([1]), plan);
  small.advance(11000, "idle", undefined, all);
  const mats = small.poses().filter((p) => p.site.startsWith("spare"));
  expect(mats).toHaveLength(4);
  expect(new Set(mats.map((p) => p.site)).size).toBe(4);
});

test("a stationary person yields in a narrow doorway and resumes the previous order", () => {
  const roster = new Set(["engineer", "tech"]);
  const watch = new Watch(new Set([1, 10]), plan);
  watch.advance(0, "work", roster, roster);
  expect(watch.command("tech", { type: "move", x: -1.741, z: 0.551 })).toBe(true);
  watch.advance(18, "work", roster, roster);
  const arrival = watch.poses()[0]!;
  const hold = [arrival.x, arrival.z];
  expect(watch.command("engineer", { type: "sit", seat: "cupEast" })).toBe(true);
  let yielded = false;
  for (let i = 1; i <= 160; i++) {
    watch.advance(18 + i * 0.1, "work", roster, roster);
    if (arrival.task === "Освобождает проход") yielded = true;
  }
  expect(yielded).toBe(true);
  expect([arrival.x, arrival.z]).toEqual(hold);
  expect(watch.poses()[1]).toMatchObject({ site: "cupEast", settled: 1 });
});

test("six simultaneous assignments receive separate physical stations in one room", () => {
  const crew = new Set(["mira", "tech", "diner", "cook", "botanist", "engineer"]);
  const watch = new Watch(new Set([1, 10]), plan);
  watch.advance(0, "work", crew, crew);
  for (const role of crew) expect(watch.command(role, { type: "post", roomId: 10 })).toBe(true);
  watch.advance(90, "work", crew, crew);
  expect(watch.poses().every((p) => p.working && p.room === 10)).toBe(true);
  const points = watch.poses().map((p) => watch.chair(p.site) ?? p);
  for (const [i, a] of points.entries())
    for (const b of points.slice(i + 1)) expect(Math.hypot(a.x - b.x, a.z - b.z)).toBeGreaterThan(0.5);
});

test("new crew members use different stations and waiting hires replace departing crew", () => {
  const all = new Set(["mira", "tech", "diner", "cook", "botanist", "engineer", "a", "b", "c", "d", "e"]);
  const watch = new Watch(new Set([1]), plan);
  watch.advance(0, "work", all, all);
  expect(watch.waiting()).toEqual(["e"]);
  expect(watch.report("ru").filter((p) => p.working)).toHaveLength(10);
  const positions = watch.poses().map((p) => watch.chair(p.site) ?? p);
  for (const [index, a] of positions.entries())
    for (const b of positions.slice(index + 1)) {
      expect(Math.hypot(a.x - b.x, a.z - b.z)).toBeGreaterThan(0.51);
    }
  watch.remove("a");
  watch.advance(1, "work", all, all);
  expect(watch.waiting()).toEqual([]);
  expect(watch.report("ru").map((p) => p.id)).toContain("e");
});
