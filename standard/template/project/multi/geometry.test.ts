import { expect, test } from "vitest";
import { inside } from "../core/geometry";

test("a point inside the field", () => {
  expect(inside(100, { x: 0, y: 99 })).toBe(true);
});

test("a point on or beyond the edge is outside", () => {
  expect(inside(100, { x: 100, y: 0 })).toBe(false);
  expect(inside(100, { x: -1, y: 5 })).toBe(false);
});
