import { describe, expect, it, vi } from "vitest";
import { marker, split } from "../../team-log/ui/web";
import { heldChances, heldDelivery, heldKey, heldRequestId, holdMore, nextLetter, releaseHeld } from "../ui/web/held";

describe("an answer written while no model is ready", () => {
  it("goes once, under one request id, and is cleared after it went", async () => {
    let release!: () => void;
    const send = vi.fn(() => new Promise<void>((resolve) => (release = resolve)));
    const clear = vi.fn();
    const deliver = heldDelivery(send, clear);
    const first = deliver("To Mars");
    expect(await deliver("To Mars")).toBe(false);
    release();
    expect(await first).toBe(true);
    expect(await deliver("To Mars")).toBe(false);
    expect(send).toHaveBeenCalledTimes(1);
    expect(clear).toHaveBeenCalledWith("To Mars");
    expect(heldRequestId("mira", "To Mars")).toBe(heldRequestId("mira", "To Mars"));
  });

  it("stays held after a failed attempt and goes on the next chance", async () => {
    const send = vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce(undefined);
    const clear = vi.fn();
    const deliver = heldDelivery(send, clear);
    expect(await deliver("To Mars")).toBe(false);
    expect(clear).not.toHaveBeenCalled();
    expect(await deliver("To Mars")).toBe(true);
    expect(clear).toHaveBeenCalledTimes(1);
  });
});

describe("two held letters with a file each", () => {
  it("keep both files as files", () => {
    let waiting: unknown = null;
    const io = { read: () => waiting, save: (_: string, v: unknown) => void (waiting = v) };
    const file = (id: string) => ({ id: id.repeat(32), size: 1, type: "text/plain", name: id + ".txt" });
    holdMore(io, "held", "the plan\n" + marker(file("a")));
    const both = split(holdMore(io, "held", "and the budget\n" + marker(file("b"))));
    expect(both).toEqual({ text: "the plan\n\nand the budget", files: [file("a"), file("b")] });
  });
});

describe("a held answer with more files than a letter takes", () => {
  it("goes four files at a time, none lost or shown as text", () => {
    let waiting: unknown = null;
    const io = { read: () => waiting, save: (_: string, v: unknown) => void (waiting = v) };
    const files = [..."abcde"].map((id) => ({ id: id.repeat(32), size: 1, type: "text/plain", name: id + ".txt" }));
    const held = holdMore(io, "held", ["the plan", ...files.map(marker)].join("\n"));
    const first = nextLetter(held);
    expect(split(first)).toEqual({ text: "the plan", files: files.slice(0, 4) });
    const rest = releaseHeld(io, "held", first)!;
    expect(split(nextLetter(rest))).toEqual({ text: "", files: files.slice(4) });
    expect(releaseHeld(io, "held", nextLetter(rest))).toBeUndefined();
  });
});

describe("a held answer after a refusal, a new thread start and another captain", () => {
  const ready = { held: true, canLink: true, connected: true, paused: false, confirmed: false, busy: false };


  it("a refused attempt is not repeated when the officer is no longer busy: only the next time the model becomes available", () => {
    const chances = heldChances();
    chances.observe(true);
    expect(chances.take(ready)).toBe(true); // the attempt; the server refuses it
    chances.observe(true);
    expect(chances.take({ ...ready, busy: true })).toBe(false);
    chances.observe(true);
    expect(chances.take(ready)).toBe(false); // busy true → false: 0 repeats
    expect(chances.take(ready)).toBe(false);
    chances.observe(false);
    chances.observe(true); // the model became available again: one more chance
    expect(chances.take(ready)).toBe(true);
    expect(chances.take(ready)).toBe(false);
  });

  it("a chance that comes while the officer is busy waits for it, once", () => {
    const chances = heldChances();
    chances.observe(true);
    expect(chances.take({ ...ready, busy: true })).toBe(false);
    expect(chances.take(ready)).toBe(true);
    expect(chances.take(ready)).toBe(false);
  });

  it("is kept per captain and per thread, not per start of the thread", () => {
    const main = { kind: "main" as const };
    expect(heldKey("u", main)).toBe(heldKey("u", { kind: "main" }));
    expect(heldKey("u", main)).not.toBe(heldKey("v", main));
    expect(heldKey("u", main)).not.toBe(heldKey("u", { kind: "child", parent: "g1" }));
    expect(heldKey("u", { kind: "child", parent: "g1" })).not.toBe(heldKey("u", { kind: "child", parent: "g2" }));
  });

  it("clearing after delivery touches only that captain's thread, and only the text that went", () => {
    const store = new Map<string, unknown>([
      [heldKey("u", { kind: "main" }), "To Mars"],
      [heldKey("v", { kind: "main" }), "To Venus"],
      [heldKey("u", { kind: "child", parent: "g1" }), "Faster"],
    ]);
    const io = { read: (k: string) => store.get(k), save: (k: string, v: unknown) => void store.set(k, v) };
    releaseHeld(io, heldKey("u", { kind: "main" }), "To Mars");
    expect(store.get(heldKey("u", { kind: "main" }))).toBeNull();
    expect(store.get(heldKey("v", { kind: "main" }))).toBe("To Venus");
    expect(store.get(heldKey("u", { kind: "child", parent: "g1" }))).toBe("Faster");
    store.set(heldKey("u", { kind: "main" }), "Another answer");
    releaseHeld(io, heldKey("u", { kind: "main" }), "To Mars");
    expect(store.get(heldKey("u", { kind: "main" }))).toBe("Another answer");
  });
});

describe("a second answer held while the first one goes", () => {
  const file = marker({ id: "f".repeat(32), name: "a.txt", type: "text/plain", size: 1 } as never);
  it.each([
    ["plain", "To Mars", "and the budget"],
    ["a file with the first", `To Mars\n${file}`, "and the budget"],
    ["only a file as the second", "To Mars", file],
  ])("goes by itself, each once, also after a reload: %s", async (_, first, second) => {
    const store = new Map<string, unknown>();
    const io = { read: (k: string) => store.get(k) ?? null, save: (k: string, v: unknown) => void store.set(k, v) };
    const sent: string[] = [];
    const chances = heldChances();
    const idle = { held: true, canLink: true, connected: true, paused: false, confirmed: false, busy: false };
    holdMore(io, "held", first);
    chances.observe(true);
    expect(chances.take(idle)).toBe(true);
    let waiting: string | undefined;
    const deliver = heldDelivery(
      async (text) => {
        sent.push(text);
        if (sent.length > 1) return;
        // Written while the officer answers the first one.
        chances.renew();
        holdMore(io, "held", second);
        expect(chances.take({ ...idle, busy: true })).toBe(false);
      },
      (text) => { waiting = releaseHeld(io, "held", text); },
    );
    await deliver(first);
    expect(waiting).toBe(second);
    // After a reload only the second one is still there.
    expect(io.read("held")).toBe(second);
    expect(chances.take(idle)).toBe(true);
    await deliver(io.read("held") as string);
    expect(sent).toEqual([first, second]);
    expect(io.read("held")).toBeNull();
    expect(chances.take(idle)).toBe(false);
  });
});
