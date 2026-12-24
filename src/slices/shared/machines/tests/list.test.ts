import { expect, test } from "vitest";
import { allOffline, keepMachines, listingInterval } from "../ui/web/client";

const machine = (id: string, online = true) => ({ id, name: id, platform: "p", online });

test("an unchanged machine list keeps the same array, a changed one replaces it", () => {
  const old = [machine("a")];
  expect(keepMachines(old, [machine("a")])).toBe(old);
  const next = [machine("a", false)];
  expect(keepMachines(old, next)).toBe(next);
  expect(keepMachines(undefined, next)).toBe(next);
});

test("a failed refresh shows every machine offline and invents none", () => {
  expect(allOffline([machine("a"), machine("b")])!.map((m) => m.online)).toEqual([false, false]);
  expect(allOffline(undefined)).toBeUndefined();
});

test("the machines are listed faster while their screen is open", () => {
  expect(listingInterval(true)).toBe(20000);
  expect(listingInterval(false)).toBe(12000);
});
