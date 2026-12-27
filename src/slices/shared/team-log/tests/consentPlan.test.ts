import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { planConsent, type ConsentPorts } from "../ui/web/consentPlan";

const agent = (id: string): Member => ({ id, name: id, kind: "agent" }) as Member;
const directory = { members: [agent("a"), agent("b"), { id: "c", name: "c", kind: "agent" } as Member] } as Directory;
const ports: ConsentPorts = {
  activeAccount: (_d, m) => (m && m.id !== "c" ? {} : undefined),
  isConnectedAgent: (_d, id) => id !== "c",
  resolveRecipient: (_d, _s, r) => ({ ok: true, recipient: agent(r?.kind === "clarification" ? r.to : "") }),
};

test("an actor without a connected account cannot consent", () => {
  expect(planConsent({ kind: "ask", id: "1", actorId: "c", text: "hi" }, directory, [], ports)).toEqual({ kind: "unavailable" });
});

test("a gather or an invite with a disconnected guest is unavailable", () => {
  expect(planConsent({ kind: "gather", id: "1", actorId: "a", initialIds: ["b", "c"] }, directory, [], ports).kind).toBe("unavailable");
  expect(planConsent({ kind: "invite", id: "1", actorId: "a", agentIds: ["c"] }, directory, [], ports).kind).toBe("unavailable");
});

test("a gather opens the meeting with its guests and message id", () => {
  expect(planConsent({ kind: "gather", id: "g", actorId: "a", initialIds: ["b"] }, directory, [], ports)).toEqual({
    kind: "meeting",
    ids: ["b"],
    options: { initialMessageId: "g" },
  });
});

test("an ask goes to the meeting members, else to every connected agent, else nowhere", () => {
  const ask = { kind: "ask", id: "q", actorId: "a", text: "t" } as const;
  expect(planConsent(ask, directory, ["b"], ports)).toMatchObject({ ids: ["b"] });
  expect(planConsent(ask, directory, [], ports)).toMatchObject({ ids: ["a", "b"] });
  expect(planConsent(ask, { members: [agent("c")] } as Directory, [], ports).kind).toBe("unavailable");
});

test("a direct message needs a reachable connected agent", () => {
  const direct = { kind: "direct", id: "d", actorId: "a", recipientId: "b", text: "t" } as const;
  expect(planConsent(direct, directory, [], ports)).toEqual({ kind: "direct", recipientId: "b" });
  expect(planConsent(direct, directory, [], { ...ports, resolveRecipient: () => ({ ok: false }) }).kind).toBe("unavailable");
  expect(planConsent({ ...direct, recipientId: "c" }, directory, [], ports).kind).toBe("unavailable");
});

test("a schedule needs only its connected actor", () => {
  expect(planConsent({ kind: "schedule", id: "s", actorId: "a", userInstruction: "", order: "o" } as never, directory, [], ports)).toEqual({ kind: "schedule" });
});

test("a parsed chat action becomes text, a refusal, or a consent request", async () => {
  const { chatAnswer } = await import("../ui/web/chatAction");
  const words = { ...(await import("../ui/web/words")).consentWords.en, invalidAction: "bad" };
  expect(chatAnswer({ kind: "text", text: "hi" }, words)).toEqual({ text: "hi" });
  expect(chatAnswer({ kind: "invalid" }, words)).toEqual({ text: "bad" });
  const proposal = { kind: "ask", id: "1", actorId: "a", text: "t" } as const;
  expect(chatAnswer({ kind: "consent", proposal }, words)).toEqual({ text: "A question for the meeting: t", consent: proposal });
});

test("what an agent asked for is told by its own words, else in a line, and nothing is said to wait", async () => {
  const { chatAnswer, storedAnswer } = await import("../ui/web/chatAction");
  const { consentWords } = await import("../ui/web/words");
  const words = consentWords.en;
  const who = { id: "1", actorId: "a" };
  const schedule = { ...who, kind: "schedule", userInstruction: "", order: "Check all", minutes: 5, once: true } as const;
  for (const [proposal, line] of [
    [schedule, "In 5 min: Check all"],
    [{ ...schedule, minutes: undefined, once: undefined, at: "09:00" }, "Daily at 09:00: Check all"],
    [{ ...who, kind: "gather", initialIds: ["b"] }, "Gathering the team."],
    [{ ...who, kind: "invite", agentIds: ["b"] }, "Inviting to the meeting."],
    [{ ...who, kind: "ask", text: "Ready?" }, "A question for the meeting: Ready?"],
    [{ ...who, kind: "direct", recipientId: "b", text: "Cost $& {m}?" }, "A letter to a colleague: Cost $& {m}?"],
  ] as const) {
    const parsed = { kind: "consent", proposal } as const;
    expect(chatAnswer({ ...parsed, words: "I will." }, words)).toEqual({ text: "I will.", consent: proposal });
    expect(chatAnswer(parsed, words)).toEqual({ text: line, consent: proposal });
    // The same after a reload of the history.
    expect(storedAnswer('{"action":"any"}', words, () => parsed)).toBe(line);
  }
});
