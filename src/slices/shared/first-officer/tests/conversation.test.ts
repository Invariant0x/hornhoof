import { expect, test } from "vitest";
import { bubbles, conversationOf, isDialogue, mayRestoreThread } from "../ui/web/officerRules";

test("only own text letters of the scope are the conversation", () => {
  const rows = [
    { senderId: "u", scope: "direct:u", text: "a" },
    { senderId: "x", scope: "direct:u", text: "b" },
    { senderId: "u", scope: "other", text: "c" },
    { senderId: "u", scope: "direct:u", text: 5 },
  ];
  expect(conversationOf(rows, "u", "direct:u")).toEqual([rows[0]]);
});

test("bubbles mark the captain's lines as mine", () => {
  expect(bubbles([{ role: "user", text: "hi" }, { role: "assistant", text: "yo" }])).toEqual([
    { who: "me", body: "hi" },
    { who: "mira", body: "yo" },
  ]);
});

test("saved lines replace the thread only for the officer, an owner, a thread and some lines", () => {
  expect(mayRestoreThread(true, true, true, 1)).toBe(true);
  expect(mayRestoreThread(false, true, true, 1)).toBe(false);
  expect(mayRestoreThread(true, false, true, 1)).toBe(false);
  expect(mayRestoreThread(true, true, false, 1)).toBe(false);
  expect(mayRestoreThread(true, true, true, 0)).toBe(false);
});

test("the dialogue is an unconfirmed main thread, an unapproved draft included", () => {
  expect(isDialogue(false, { kind: "main" })).toBe(true);
  expect(isDialogue(true, { kind: "main" })).toBe(false);
  expect(isDialogue(false, { kind: "main", draft: {} })).toBe(true);
  expect(isDialogue(false, { kind: "branch" })).toBe(false);
  expect(isDialogue(false, undefined)).toBe(false);
});
