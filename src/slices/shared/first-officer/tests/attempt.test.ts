import { describe, expect, it } from "vitest";
import { stableRequestId } from "../../inbox/ui/web";
import { attemptAnswered, attemptTurnKey, forgetAttempt } from "../ui/web/attempt";
import { heldKey } from "../ui/web/held";

describe("one attempt of the captain is one request id", () => {
  const memory = () => {
    const store = new Map<string, unknown>();
    return { read: (k: string) => store.get(k), save: (k: string, v: unknown) => void store.set(k, v) };
  };
  let n = 0;
  const makeKey = () => `turn${++n}`;
  const attempt = { kind: "mission" as const, recipient: "mira", scope: heldKey("u", { kind: "main" }) };
  /** The host's sending, with a fake transport: refuses while `down`, and records the request ids it was given. */
  const sender = (io: ReturnType<typeof memory>, ids: string[], down: { on: boolean }) => async (text: string) => {
    const key = attemptTurnKey(io, { ...attempt, text }, makeKey);
    const id = stableRequestId("mission", attempt.recipient, key, text);
    ids.push(id);
    if (down.on) throw new Error("refused");
    attemptAnswered(io, attempt);
    return id;
  };


  it("a refusal and a retry of the same text send under one id; after the answer the same text is a new letter", async () => {
    const io = memory();
    const ids: string[] = [];
    const down = { on: true };
    const send = sender(io, ids, down);
    await expect(send("  To Mars ")).rejects.toThrow("refused");
    await expect(send("To Mars")).rejects.toThrow("refused");
    down.on = false;
    await send("To Mars");
    expect(new Set(ids).size).toBe(1);
    await send("To Mars");
    expect(new Set(ids).size).toBe(2);
    expect(ids[3]).not.toBe(ids[2]);
  });

  it("the key lives with the draft: a reload retries under the same id, a changed text starts a new letter", async () => {
    const io = memory();
    const ids: string[] = [];
    const down = { on: true };
    await expect(sender(io, ids, down)("To Mars")).rejects.toThrow();
    await expect(sender(io, ids, down)("To Mars")).rejects.toThrow(); // a new page load, the same store
    await expect(sender(io, ids, down)("To Venus")).rejects.toThrow();
    expect(ids[0]).toBe(ids[1]);
    expect(ids[2]).not.toBe(ids[0]);
  });

  it("another addressee, kind or captain's scope never shares a key", () => {
    const io = memory();
    const base = attemptTurnKey(io, { ...attempt, text: "Hi" }, makeKey);
    expect(attemptTurnKey(io, { ...attempt, recipient: "dev", text: "Hi" }, makeKey)).not.toBe(base);
    expect(attemptTurnKey(io, { ...attempt, kind: "chat", text: "Hi" }, makeKey)).not.toBe(base);
    expect(attemptTurnKey(io, { ...attempt, scope: heldKey("v", { kind: "main" }), text: "Hi" }, makeKey)).not.toBe(base);
    expect(attemptTurnKey(io, { ...attempt, text: "Hi" }, makeKey)).toBe(base);
  });
});

describe("a letter that left the queue", () => {
  const releasing = () => {
    const store = new Map<string, unknown>();
    const io = { read: (k: string) => store.get(k), save: (k: string, v: unknown) => void store.set(k, v) };
    let turn = 0;
    const makeKey = () => `turn${++turn}`;
    const attempt = { kind: "mission" as const, recipient: "mira", scope: "thread", text: "To Mars" };
    const requestIdNow = () => stableRequestId("mission", "mira", attemptTurnKey(io, attempt, makeKey), attempt.text);
    const sent = requestIdNow();
    return { io, sent, attempt, makeKey };
  };


  it("closing one letter's attempt keeps the attempt of a later one", () => {
    const { io, sent, attempt, makeKey } = releasing();
    const later = { ...attempt, text: "And then Venus" };
    const key = attemptTurnKey(io, later, makeKey);
    forgetAttempt(io, "mira", { requestId: sent, text: "To Mars" }, ["thread"]);
    expect(attemptTurnKey(io, later, makeKey)).toBe(key);
  });
});
