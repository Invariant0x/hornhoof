import { expect, test } from "vitest";
import { conversationOf, mayRestoreThread } from "../ui/web/officerRules";

test("only own text letters of the scope are the conversation", () => {
  const rows = [
    { senderId: "u", scope: "direct:u", text: "a" },
    { senderId: "x", scope: "direct:u", text: "b" },
    { senderId: "u", scope: "other", text: "c" },
    { senderId: "u", scope: "direct:u", text: 5 },
  ];
  expect(conversationOf(rows, "u", "direct:u")).toEqual([rows[0]]);
});

test("saved lines replace the thread only for an owner, a thread and some lines", () => {
  expect(mayRestoreThread(true, true, 1)).toBe(true);
  expect(mayRestoreThread(false, true, 1)).toBe(false);
  expect(mayRestoreThread(true, false, 1)).toBe(false);
  expect(mayRestoreThread(true, true, 0)).toBe(false);
});
