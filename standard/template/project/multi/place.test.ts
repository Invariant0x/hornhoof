import { expect, test } from "vitest";
import { placeObject } from "../logic/place";

test("an object inside the field is placed", () => {
  expect(placeObject([], { id: "a", x: 1, y: 2 })).toEqual([{ id: "a", x: 1, y: 2 }]);
});

test("a point outside the field and a taken id change nothing", () => {
  const one = [{ id: "a", x: 1, y: 1 }];
  expect(placeObject(one, { id: "b", x: 100, y: 0 })).toBe(one);
  expect(placeObject(one, { id: "a", x: 2, y: 2 })).toBe(one);
});
