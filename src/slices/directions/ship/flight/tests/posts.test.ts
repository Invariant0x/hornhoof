import { expect, test } from "vitest";
import { rooms } from "../ui/web/bridge/plan";
import { readPosts, withPost } from "../ui/web/bridge/posts";

test("posts for rooms that no longer exist are dropped, junk reads as none", () => {
  const room = rooms[0]!.id;
  expect(readPosts({ a: room, b: -5 })).toEqual({ a: room });
  expect(readPosts(null)).toEqual({});
  expect(readPosts("x")).toEqual({});
});

test("a member is sent to a room or released without changing the original", () => {
  const before = { a: 1 };
  expect(withPost(before, "b", 2)).toEqual({ a: 1, b: 2 });
  expect(withPost(before, "a")).toEqual({});
  expect(before).toEqual({ a: 1 });
});
