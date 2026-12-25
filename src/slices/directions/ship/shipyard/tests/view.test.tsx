import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { canOrder, cost, describe, lockReason, state } from "../ui/web/catalog";
import { advance, buildTime, preview, reserve, restoredElapsed, spent } from "../ui/web/order";
import View from "../ui/web/view";
import plan from "../contract/plan.json";

test("all 26 modules are priced, the pilot's cabin free, and each says what it is for", () => {
  const ids = Array.from({ length: 26 }, (_, i) => i + 1);
  expect(cost(1)).toBe(0);
  expect(cost(10)).toBeGreaterThanOrEqual(3);
  expect(cost(10)).toBeLessThanOrEqual(6);
  for (const id of ids) {
    expect(describe(id, []).text).not.toContain("не указано");
    if (id === 1) continue;
    expect(cost(id)).toBeGreaterThanOrEqual(3);
    expect(cost(id)).toBeLessThanOrEqual(75);
  }
  expect(preview([1]).credits).toBe(ids.reduce((sum, id) => sum + cost(id), 0));
  expect(() => cost(27)).toThrow(RangeError);
});
test("the published plan names each compartment as the English yard does", () => {
  for (const room of plan.rooms) {
    expect(room.en).toBe(describe(room.id, []).name);
    expect(room.for.length).toBeLessThanOrEqual(40);
  }
});
test("a free place and enough materials are all an order needs; a pause holds it", () => {
  expect(canOrder(10, [1], [10], 0)).toBe(false);
  expect(lockReason(10, [1], [10], 0)?.text).toBe("Need 3 materials");
  expect(lockReason(17, [1], [17], 7)?.text).toBe("Need 8 materials");
  expect(lockReason(17, [1], [17], 15)).toBeNull();
  for (const id of [10, 17, 19]) expect(state(id, [1], [10, 17, 19], cost(id), false)).toBe("Build");
  expect(state(17, [1], [10], 120, false)).toBe("No docking port");
  expect(state(19, [1, 19], [19], 120, false)).toBe("Aboard");
  expect(state(10, [1], [10], 120, true)).toBe("Paused");
  expect(state(10, [1], [10], cost(10) - 1, false)).toBe("Not enough materials");
});
test("the galley and mess hall free the original cabin furniture", () => {
  expect(describe(1, [1]).text).toMatch(/galley|kitchen/i);
  expect(describe(1, [1, 11]).text).toMatch(/equipment/i);
  expect(describe(10, [1, 10]).text).toMatch(/table/i);
  expect(describe(10, [1, 10, 12]).text).toMatch(/four bunks/i);
  expect(describe(17, []).department).toBe(describe(19, []).department);
});

test("one paid order survives a pause and enters the walkable list only once", () => {
  const solo = preview([1]);
  expect(reserve(solo, 3, [10])).toBe(solo);
  expect(reserve({ ids: [1], credits: cost(10) - 1 }, 10, [10]).job).toBeUndefined();
  const order = reserve(solo, 10, [10]);
  expect(reserve(order, 10, [10])).toBe(order);
  expect(advance(order, 0)).toBe(order);
  const complete = advance(JSON.parse(JSON.stringify(advance(order, buildTime - 1))), 1);
  expect(complete).toEqual(preview([1, 10]));
  expect(advance(complete, buildTime)).toBe(complete);
});

test("the same tariff covers pending and installed rooms and never charges for the pilot", () => {
  const start = preview([1]);
  const order = reserve(start, 10, [10], { id: 10, parent: "1.0", entry: "10.0", gap: 1.375 });
  expect(spent(start)).toBe(0);
  expect(spent(order)).toBe(cost(10));
  const installed = advance(order, buildTime);
  expect(spent(installed)).toBe(spent(order));
  expect(spent(reserve(installed, 2, [2]))).toBe(cost(10) + cost(2));
  expect(installed.joints).toEqual([order.job?.joint]);
});

test("saves written before the duration changed keep their fraction of work", () => {
  expect(restoredElapsed({ id: 10, elapsed: 7000 })).toBe(21000);
  expect(restoredElapsed({ id: 10, elapsed: 7000, duration: 60000 })).toBe(7000);
});

test("yard counts only orderable rooms and says what a locked one lacks", () => {
  const rooms = [
    { id: 1, name: "Cockpit" },
    { id: 10, name: "Living Quarters" },
    { id: 17, name: "Engine Room" },
  ];
  const empty = renderToStaticMarkup(<View rooms={rooms} built={[1]} available={[10, 17]} selected={17} />);
  for (const text of ["Available <small>0</small>", "Aboard <small>1</small>", "Need 3 materials", "0 / 15"])
    expect(empty).toContain(text);
  const unlocked = renderToStaticMarkup(<View rooms={rooms} built={[1]} available={[10, 17]} credits={7} selected={17} />);
  for (const text of ["Available <small>1</small>", "Need 8 materials", "7 / 15"]) expect(unlocked).toContain(text);
});
