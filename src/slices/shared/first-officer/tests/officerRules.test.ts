import { describe, expect, it, test } from "vitest";
import type { QueueLetter } from "../../inbox/ui/web";
import { mayShowConversation, officerInstructions, prepareGate, queueOf } from "../ui/web/officerRules";
import { officerWords } from "../ui/web/words";

const LANGUAGES = ["en", "ru", "pt-BR"] as const;

test("the instructions join the role and the skills, skipping blanks", () => {
  expect(officerInstructions("role", "skills")).toBe("role\n\nskills");
  expect(officerInstructions("role", "")).toBe("role");
});

test("only the officer's conversation depends on the thread", () => {
  expect(mayShowConversation(false, { kind: "branch" }, true)).toBe(true);
  expect(mayShowConversation(true, undefined, true)).toBe(true);
  expect(mayShowConversation(true, { kind: "main" }, false)).toBe(true);
  expect(mayShowConversation(true, { kind: "main", draft: {} }, false)).toBe(true);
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

test("officer copy has no queue complaints, unblock wording or technical readiness notices", () => {
  for (const language of LANGUAGES) {
    const dict = officerWords[language];
    expect(dict).not.toHaveProperty("unblock");
    expect(dict).not.toHaveProperty("unblocked");
    expect(dict).not.toHaveProperty("queued");
    expect(dict).not.toHaveProperty("queueStopped");
    expect(dict).not.toHaveProperty("queueAction");
    expect(dict).not.toHaveProperty("openFailed");
    expect(JSON.stringify(dict)).not.toMatch(/queue|unblock|очеред|разблокир|fila|desbloquear/i);
  }
});

describe("the captain's part of the officer's queue", () => {
  const letter = (id: string, over: Partial<QueueLetter> = {}): QueueLetter => ({
    id,
    requestId: `mission_${id}`,
    sender: { kind: "person", id: "u" },
    scope: "direct:u",
    text: `text ${id}`,
    receivedAt: `2026-12-21T10:0${id.length}:00Z`,
    deliveryState: "pending",
    ...over,
  });
  it("the server's time has nine digits of fraction and still orders the lines", () => {
    const state = queueOf(
      {
        letters: [
          letter("late", { receivedAt: "2026-12-21T10:00:00.900000001Z", deliveryState: "pending" }),
          letter("a", { receivedAt: "2026-12-21T10:00:00.100000123Z", deliveryState: "pending" }),
        ],
      },
      "u",
      "direct:u",
    );
    expect(state.waiting.map((l) => l.id)).toEqual(["a", "late"]);
  });

  it("a command of the mission is not a line of the chat", () => {
    const state = queueOf({ letters: [letter("m", { scope: "mission" })] }, "u", "direct:u");
    expect(state.waiting).toEqual([]);
  });

  it("waiting letters are due again under their own request ids, oldest first, both scopes", () => {
    const state = queueOf(
      {
        letters: [
          letter("b", { receivedAt: "2026-12-21T10:01:00Z" }),
          letter("m", { scope: "mission", receivedAt: "2026-12-21T10:02:00Z" }),
          letter("a", { receivedAt: "2026-12-21T10:00:00Z" }),
          letter("c", { deliveryState: "claimed" }),
          letter("o", { deliveryKind: "opening" }),
        ],
      },
      "u",
      "direct:u",
    );
    expect(state.due.map((l) => [l.requestId, l.scope])).toEqual([
      ["mission_a", "direct:u"],
      ["mission_b", "direct:u"],
      ["mission_m", "mission"],
    ]);
  });

  it("another captain's letters, answered letters, first turns and empty texts are not the captain's waiting lines", () => {
    const state = queueOf(
      {
        letters: [
          letter("x", { sender: { kind: "person", id: "v" } }),
          letter("d", { deliveryState: "completed" }),
          letter("o", { deliveryKind: "opening", deliveryState: "pending" }),
          letter("e", { text: "  " }),
          letter("g", { sender: { kind: "agent", id: "mira" } }),
        ],
      },
      "u",
      "direct:u",
    );
    expect(state.waiting).toEqual([]);
    expect(queueOf({}, "u", "direct:u")).toEqual({ waiting: [], due: [] });
  });
});
