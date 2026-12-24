import { expect, test } from "vitest";
import type { LifeSnapshot } from "@contract";
import { newer } from "../ui/web/useLife";

const snapshot = (revision: number): LifeSnapshot => ({
  revision,
  seconds: revision * 10,
  paused: false,
  initiative: true,
  people: [],
  items: [],
  surfaces: [],
  goods: { tea: 1, cocoa: 1, rations: 1, reserve: 1, order: 50 },
  events: [],
  initiatives: [],
});

test("a slow older life snapshot never replaces a newer one; 204 keeps the current one", () => {
  const fresh = snapshot(5);
  expect(newer(undefined, fresh)).toBe(fresh);
  expect(newer(fresh, snapshot(4))).toBe(fresh);
  expect(newer(fresh, undefined)).toBe(fresh);
  const next = snapshot(6);
  expect(newer(fresh, next)).toBe(next);
});

test("a member is a person of the life snapshot only when listed", async () => {
  const { hasPerson } = await import("../ui/web/useLife");
  const snapshot = { people: [{ id: "a" }] } as never;
  expect(hasPerson(snapshot, "a")).toBe(true);
  expect(hasPerson(snapshot, "b")).toBe(false);
  expect(hasPerson(undefined, "a")).toBe(false);
});
