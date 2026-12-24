import { expect, test } from "vitest";
import { allOffline, listingInterval } from "../ui/web/client";

const machine = (id: string, online = true) => ({ id, name: id, platform: "p", online });

test("a failed refresh shows every machine offline and invents none", () => {
  expect(allOffline([machine("a"), machine("b")])!.map((m) => m.online)).toEqual([false, false]);
  expect(allOffline(undefined)).toBeUndefined();
});

test("the machines are listed faster while their screen is open", () => {
  expect(listingInterval(true)).toBe(20000);
  expect(listingInterval(false)).toBe(12000);
});
