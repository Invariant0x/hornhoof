import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import type { Member, ModelOption } from "@contract";
import { BUSY_TRIES, BUSY_WAIT, busyRefusal } from "../ui/web/busy";
import { readCatalog, type Catalog } from "../ui/web/catalogRead";
import { afterTerminal, showFacts, type Seen } from "../ui/web/factsReader";
import { runsOn, type Facts } from "../ui/web/runsOn";

// U2/F46, the captain's check: card → live terminal → back kept "Not read from the CLI yet" until F5. The crew panel
// stays mounted under the terminal (so the card's draft survives), so the card reads its agent again when the terminal
// closes: by that event, never on a clock. A read the server refuses as busy (409) is tried again after a short wait,
// with no failure on the screen until the last try.

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const said: Facts = { model: "Gemini Neon", effort: "high", modelSource: "cli", effortSource: "cli" };
const lara: Member = { id: "lara", name: "Lara", role: "Developer", kind: "agent", subscriptionId: "ag" };
const served: ModelOption[] = [
  { id: "gemini-4-neon", name: "Gemini Neon", efforts: ["low", "medium", "high", "xhigh"] },
  { id: "gemini-4-flash", name: "Gemini Flash", efforts: ["low", "medium"] },
];
// The server's busy answer: the old one has no code, the new one (fork-f73, 39ebb4b4) says "busy".
const busyOld = () => new ApiError(409, "Операция уже выполняется, повторите позже");
const busyNew = () => Object.assign(new ApiError(409, "Операция уже выполняется, повторите позже"), { code: "busy" });

async function settle() {
  for (let i = 0; i < 20; i++) await Promise.resolve();
}

function answering<T>(answers: (T | Error)[], fallback: T) {
  let calls = 0;
  const load = () => {
    calls++;
    const next = answers.shift() ?? fallback;
    return next instanceof Error ? Promise.reject(next) : Promise.resolve(next);
  };
  return { load, calls: () => calls };
}

// The card as its hook lives it: shown once, then the live terminal opened over it and closed; a new round reads.
function card(key: string, answers: (Facts | Error)[]) {
  const source = answering(answers, said);
  const told: Facts[] = [];
  let seen: Seen = { open: false, round: 0 };
  let stop = showFacts(key, seen.round, source.load, (value) => told.push(value));
  return {
    told,
    reads: source.calls,
    terminal(open: boolean) {
      const next = afterTerminal(seen, open);
      if (next.round !== seen.round) {
        stop();
        stop = showFacts(key, next.round, source.load, (value) => told.push(value));
      }
      seen = next;
    },
  };
}

test("after the live terminal closes the card reads its agent again, once; opening it reads nothing", async () => {
  const shown = card("ag\0lara-close", [{}, said]);
  await settle();
  expect(shown.reads()).toBe(1);
  expect(shown.told).toEqual([{}]);
  shown.terminal(true);
  await settle();
  expect(shown.reads()).toBe(1);
  shown.terminal(false);
  await settle();
  expect(shown.reads()).toBe(2);
  expect(shown.told.at(-1)).toEqual(said);
  expect(runsOn(lara, "Antigravity", served, shown.told.at(-1))).toMatchObject({
    model: { id: "gemini-4-neon", name: "Gemini Neon" },
    effort: "high",
  });
  // Each closing is one more read; the same state told twice is no event.
  shown.terminal(false);
  shown.terminal(true);
  shown.terminal(true);
  shown.terminal(false);
  await settle();
  expect(shown.reads()).toBe(3);
});

test("no polling: no timer stays after the reads, and an hour later nothing more was read", async () => {
  const shown = card("ag\0lara-quiet", [{}, said]);
  await settle();
  shown.terminal(true);
  shown.terminal(false);
  await settle();
  expect(vi.getTimerCount()).toBe(0);
  const before = shown.reads();
  await vi.advanceTimersByTimeAsync(3_600_000);
  expect(shown.reads()).toBe(before);
  expect(vi.getTimerCount()).toBe(0);
});

test("409 busy on the facts: one short wait, the same read again, and the card has the data", async () => {
  const shown = card("ag\0lara-busy", [busyOld(), said]);
  await settle();
  expect(shown.reads()).toBe(1);
  expect(shown.told).toEqual([]);
  // One wait, a single timer, not a repeating one.
  expect(vi.getTimerCount()).toBe(1);
  await vi.advanceTimersByTimeAsync(BUSY_WAIT);
  await settle();
  expect(shown.reads()).toBe(2);
  expect(shown.told).toEqual([said]);
  expect(vi.getTimerCount()).toBe(0);
});

test("409 busy on the model list: loading, then the list; the card never shows the failure on the way", async () => {
  const statuses: Catalog["status"][] = [];
  const source = answering<readonly ModelOption[]>([busyNew(), busyOld()], served);
  readCatalog("ag:lara", source.load, (catalog) => statuses.push(catalog.status));
  await settle();
  await vi.advanceTimersByTimeAsync(BUSY_WAIT * BUSY_TRIES);
  await settle();
  expect(source.calls()).toBe(3);
  expect(statuses).toEqual(["loading", "ready"]);
  expect(vi.getTimerCount()).toBe(0);
});

test("only busy is waited out; the failure is shown after the last try, and a card that went away stops waiting", async () => {
  expect(busyRefusal(busyOld())).toBe(true);
  expect(busyRefusal(busyNew())).toBe(true);
  // Another 409 with its own code, another status, or no server answer at all is not "busy".
  expect(busyRefusal(Object.assign(new ApiError(409, "changed"), { code: "profile_changed" }))).toBe(false);
  expect(busyRefusal(new ApiError(409, "owner_action_required"))).toBe(false);
  expect(busyRefusal(new ApiError(503, "Работа на паузе"))).toBe(false);
  expect(busyRefusal(new Error("busy"))).toBe(false);

  const statuses: Catalog["status"][] = [];
  const always = answering<readonly ModelOption[]>([busyOld(), busyOld(), busyOld(), busyOld()], served);
  readCatalog("ag:lara", always.load, (catalog) => statuses.push(catalog.status));
  await settle();
  for (let tried = 1; tried < BUSY_TRIES; tried++) {
    expect(statuses).toEqual(["loading"]);
    await vi.advanceTimersByTimeAsync(BUSY_WAIT * tried);
    await settle();
  }
  expect(always.calls()).toBe(BUSY_TRIES);
  expect(statuses).toEqual(["loading", "error"]);

  const gone = answering<readonly ModelOption[]>([busyOld()], served);
  const stop = readCatalog("ag:lara", gone.load, () => {});
  await settle();
  stop();
  await vi.advanceTimersByTimeAsync(BUSY_WAIT * BUSY_TRIES);
  await settle();
  expect(gone.calls()).toBe(1);
  expect(vi.getTimerCount()).toBe(0);
});

test("the draft stays: what the owner picked is kept over the facts read again, which are only told beside it", async () => {
  const draft: Member = { ...lara, model: "gemini-4-flash", effort: "low" };
  const shown = card("ag\0lara-draft", [{}, busyOld(), said]);
  await settle();
  shown.terminal(true);
  shown.terminal(false);
  await settle();
  await vi.advanceTimersByTimeAsync(BUSY_WAIT);
  await settle();
  expect(shown.told.at(-1)).toEqual(said);
  const after = runsOn(draft, "Antigravity", served, shown.told.at(-1));
  expect(after.model).toEqual({ id: "gemini-4-flash", name: "Gemini Flash" });
  expect(after.effort).toBe("low");
  expect(after.said).toEqual({ model: "Gemini Neon", effort: "high", when: "now" });
});
