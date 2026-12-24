import { expect, test } from "vitest";
import { neighboursOf } from "../ui/web/bridge/plan";

test("each room lists the rooms it is linked to, from either end of a link", () => {
  expect(neighboursOf({ ids: [1, 2, 3], links: [{ a: 1, b: 2 }, { a: 3, b: 2 }] })).toEqual({ 1: [2], 2: [1, 3], 3: [2] });
});
