import { expect, test } from "vitest";
import { furnishings, furnitureMoves, maySaveLayout, validateLayout } from "../ui/web/model";

test("with no layout nothing is away from home", () => {
  expect(furnitureMoves([], undefined)).toBeUndefined();
});

test("the moves are listed in furniture code order", () => {
  const rooms = [...new Set(furnishings.map((f) => f.room))];
  const moves = furnitureMoves(rooms, undefined) ?? [];
  const codes = moves.map((m) => m.code);
  expect(codes).toEqual(Array.from(codes).sort((a, b) => a - b));
});

test("only the owner saves, and not while paused or building", () => {
  const layout = { rooms: [], placements: [] } as never;
  const ok = validateLayout(layout) === "ok";
  expect(maySaveLayout(true, false, false, layout)).toBe(ok);
  expect(maySaveLayout(false, false, false, layout)).toBe(false);
  expect(maySaveLayout(true, true, false, layout)).toBe(false);
  expect(maySaveLayout(true, false, true, layout)).toBe(false);
});

test("two layouts are the same when they serialise alike", async () => {
  const { sameLayout } = await import("../ui/web/model");
  expect(sameLayout(undefined, undefined)).toBe(true);
  expect(sameLayout({ rooms: [1], placements: [] } as never, { rooms: [1], placements: [] } as never)).toBe(true);
  expect(sameLayout({ rooms: [1], placements: [] } as never, undefined)).toBe(false);
});
