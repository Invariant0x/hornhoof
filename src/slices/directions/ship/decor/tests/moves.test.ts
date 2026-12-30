import { expect, test } from "vitest";
import { furnishings, furnitureMoves, maySaveLayout, rebaseLayout } from "../ui/web/model";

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
  expect(maySaveLayout(true, false, false)).toBe(true);
  expect(maySaveLayout(false, false, false)).toBe(false);
  expect(maySaveLayout(true, true, false)).toBe(false);
  expect(maySaveLayout(true, false, true)).toBe(false);
});

test("an unsaved move stays over a record the crew changed meanwhile", () => {
  const at = (code: number, x: number) => ({ code, room: 1, x, y: 0, turn: 0 });
  const base = { rooms: [1], items: [at(1, 1), at(2, 2)] };
  const draft = { rooms: [1], items: [at(1, 5)] };
  const next = { rooms: [1], items: [at(1, 1), at(2, 2), at(3, 3)] };
  expect(rebaseLayout(base, draft, next).items).toEqual([at(1, 5), at(3, 3)]);
});

test("two layouts are the same when they serialise alike", async () => {
  const { sameLayout } = await import("../ui/web/model");
  expect(sameLayout(undefined, undefined)).toBe(true);
  expect(sameLayout({ rooms: [1], placements: [] } as never, { rooms: [1], placements: [] } as never)).toBe(true);
  expect(sameLayout({ rooms: [1], placements: [] } as never, undefined)).toBe(false);
});
