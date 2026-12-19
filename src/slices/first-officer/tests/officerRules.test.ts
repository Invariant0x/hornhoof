import { expect, test } from "vitest";
import { mayOpenOfficer, mayShowConversation, officerInstructions, prepareGate } from "../ui/web/officerRules";

const ready = { prompt: "p", owner: true, canLink: true, paused: false, confirmed: false, typed: 0 };

test("the instructions join the role and the skills, skipping blanks", () => {
  expect(officerInstructions("role", "skills")).toBe("role\n\nskills");
  expect(officerInstructions("role", "")).toBe("role");
});

test("the officer opens only an untouched main thread for a free, linked, unconfirmed owner", () => {
  expect(mayOpenOfficer({ kind: "main" }, ready)).toBe(true);
  expect(mayOpenOfficer(undefined, ready)).toBe(false);
  for (const thread of [{ kind: "branch" }, { kind: "main", parent: "x" }, { kind: "main", plan: {} }, { kind: "main", draft: {} }, { kind: "main", history: [1] }])
    expect(mayOpenOfficer(thread, ready)).toBe(false);
  for (const patch of [{ prompt: "" }, { owner: false }, { canLink: false }, { paused: true }, { confirmed: true }, { typed: 1 }])
    expect(mayOpenOfficer({ kind: "main" }, { ...ready, ...patch })).toBe(false);
});

test("only the officer's conversation depends on the thread", () => {
  expect(mayShowConversation(false, { kind: "branch" }, true)).toBe(true);
  expect(mayShowConversation(true, undefined, true)).toBe(true);
  expect(mayShowConversation(true, { kind: "main" }, false)).toBe(true);
  expect(mayShowConversation(true, { kind: "main", draft: {} }, false)).toBe(false);
  expect(mayShowConversation(true, { kind: "main" }, true)).toBe(false);
});

test("preparing the plan skips, refuses or goes", () => {
  const ok = { hasThread: true, hasOfficer: true, busy: false, preparing: false, canPrepare: true, paused: false, linked: true };
  expect(prepareGate(ok)).toBe("go");
  expect(prepareGate({ ...ok, busy: true })).toBe("skip");
  expect(prepareGate({ ...ok, canPrepare: false })).toBe("skip");
  expect(prepareGate({ ...ok, paused: true })).toBe("paused");
  expect(prepareGate({ ...ok, linked: false })).toBe("unavailable");
});

test("only a local model is held to the closed plan grammar", async () => {
  const { planSchemaFor } = await import("../ui/web/officerRules");
  expect(planSchemaFor("Local model", "main", (k) => `schema:${k}`)).toBe("schema:main");
  expect(planSchemaFor("Codex", "main", () => "x")).toBeUndefined();
});

test("the mailbox unblocks only when blocked on the one failed mission letter", async () => {
  const { blockedOnly } = await import("../ui/web/officerRules");
  expect(blockedOnly({ scope: "mission", letterIds: ["a"] }, "a")).toBe(true);
  expect(blockedOnly({ scope: "mission", letterIds: ["a", "b"] }, "a")).toBe(false);
  expect(blockedOnly({ scope: "direct", letterIds: ["a"] }, "a")).toBe(false);
  expect(blockedOnly({ scope: "mission", letterIds: ["b"] }, "a")).toBe(false);
  expect(blockedOnly(null, "a")).toBe(false);
});
