import { expect, test } from "vitest";
import type { WorldSnapshot } from "../contract/world";
import { facesAt, newer } from "../ui/web/useLife";

const snapshot = (revision: number): WorldSnapshot => ({
  revision,
  seconds: revision * 10,
  paused: false,
  alive: true,
  people: [],
  things: [],
  places: [],
  events: [],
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

test("each face the server names gets one address inside this version of the world", () => {
  expect(facesAt("/scene/", "ab1", { mira: "people/f02.webp" })).toEqual({ mira: "/scene/assets/people/f02.webp?v=ab1" });
  expect(facesAt("/scene/", undefined, { mira: "people/f02.webp" })).toBeUndefined();
  expect(facesAt("/scene/", "ab1", undefined)).toBeUndefined();
});
