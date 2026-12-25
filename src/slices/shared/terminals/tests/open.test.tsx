import type React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { ApiError } from "#api";
import { copy } from "../ui/web/copy";
import { createLiveChannel, type LiveRequest } from "../ui/web/live";
import type { Assignment, TerminalChannel, TerminalFrame } from "../ui/web/session";
import View, { Unavailable, failure, phaseName, phaseText, viewOnly, withoutScreen } from "../ui/web/view";
import viewSource from "../ui/web/view.tsx?raw";

// TERMINAL-ETA item 2: opening the terminal asks for the lane; no dead end, and "view only" only where the server said so.
const languages = ["en", "ru", "pt-BR"] as const;
const assignment: Assignment = {
  memberId: "a",
  subscriptionId: "s",
  ownerId: "h",
  provider: "antigravity",
  machineId: "x",
  profileId: "confirmed",
};
const directory: Directory = {
  members: [{ id: "a", kind: "agent", name: "Lara", role: "Analyst", subscriptionId: "s" }],
  subscriptions: [{ id: "s", name: "Project", ownerId: "h", provider: "antigravity", enabled: true, machineId: "x", profileId: "confirmed" }],
  machines: [{ id: "x", name: "Mac x", online: true, platform: "macOS" }],
};
const options = { pollMs: 10, idlePollMs: 20, maxPollMs: 40, requestTimeoutMs: 1000, backoffMs: 100, maxBackoffMs: 400, waitMs: 500 };

function mirror(extra: Record<string, unknown> = {}) {
  return {
    state: "starting",
    profileId: "confirmed",
    agentId: "a",
    kind: "antigravity",
    machineId: "x",
    cols: 80,
    rows: 24,
    historyLines: 0,
    busy: false,
    write: true,
    connection: "c1",
    cursor: 0,
    ...extra,
  };
}

afterEach(() => vi.useRealTimers());
const inLanguage = (language: (typeof languages)[number], node: React.ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

test("opening the terminal asks the server to start the lane, on every attach of this view", async () => {
  vi.useFakeTimers();
  const bodies: Record<string, unknown>[] = [];
  const request = vi.fn<LiveRequest>(async (_, body) => {
    bodies.push(body);
    return body.action === "attach" ? mirror({ state: "no-lane", connection: undefined }) : mirror();
  });
  const frames: TerminalFrame[] = [];
  const view = createLiveChannel(request, options)(assignment, "act").attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.advanceTimersByTimeAsync(1200);
  view.dispose();
  const attaches = bodies.filter((b) => b.action === "attach");
  expect(attaches.length).toBeGreaterThanOrEqual(2);
  for (const body of attaches) expect(body.start).toBe(true);
  // Only attach asks for the lane: reads, resizes and typing never start anything.
  for (const body of bodies.filter((b) => b.action !== "attach")) expect(body).not.toHaveProperty("start");
});

test("a lane that is not running is not a dead end: it is a state with a screen, never 'no session'", () => {
  expect(withoutScreen("no-lane")).toBe(false);
  for (const language of languages) {
    const words = copy[language];
    expect(phaseName("no-lane", words)).not.toBe(phaseName("failed", words));
    expect(words.nolane).not.toMatch(/No session|Нет сеанса|Sem sessão/);
    expect(phaseText("no-lane", words)).toBeTruthy();
  }
});

function channel(): TerminalChannel {
  return { activation: "1", assignment, attach: () => ({ send: vi.fn(), dispose: vi.fn() }) };
}

test("'view only' is not claimed before the server has said write:false", () => {
  for (const language of languages) {
    for (const placement of ["page", "screen"] as const) {
      const html = inLanguage(language, <View directory={directory} memberId="a" channel={channel()} placement={placement} onBack={vi.fn()} />);
      expect(html, language).not.toContain(copy[language].readOnly);
      expect(html, language).not.toContain(copy[language].viewNote);
    }
  }
});

test("'view only' is said of a connected console the server refused to type into, never of starting, paused or unavailable", () => {
  const screen = { cols: 80, rows: 24, historyLines: 0, kind: "antigravity" as const, busy: false };
  expect(viewOnly({ phase: "live", screen: { ...screen, write: false } })).toBe(true);
  expect(viewOnly({ phase: "owner-action", screen: { ...screen, write: false } })).toBe(true);
  expect(viewOnly({ phase: "live", screen: { ...screen, write: true } })).toBe(false);
  for (const phase of ["opening", "starting", "paused", "unavailable", "no-lane"] as const)
    expect(viewOnly({ phase, screen: { ...screen, write: false } }), phase).toBe(false);
  expect(viewOnly({ phase: "live" })).toBe(false);
});

test("while the lane starts, the same attach is asked again about once a second (fork-f73 contract)", async () => {
  vi.useFakeTimers();
  let attaches = 0;
  const request = vi.fn<LiveRequest>(async (_, body) => {
    if (body.action !== "attach") return mirror({ state: "live" });
    attaches += 1;
    return attaches === 1 ? mirror({ state: "starting", write: false, connection: undefined }) : mirror({ state: "live" });
  });
  const frames: TerminalFrame[] = [];
  const { waitMs: _, ...defaults } = options;
  const view = createLiveChannel(request, defaults)(assignment, "act").attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.advanceTimersByTimeAsync(1100);
  view.dispose();
  expect(attaches).toBe(2);
  expect(frames.filter((f) => f.type === "mirror").map((f) => (f as { state: string }).state)).toEqual(["starting", "live"]);
});

test("a start that failed says so and offers to try again, in every language", () => {
  for (const language of languages) {
    const words = copy[language];
    const html = inLanguage(language, <Unavailable reason={phaseText("unavailable", words)!} onRetry={vi.fn()} />);
    expect(html).toContain(words.unavailableText);
    expect(html).toContain(words.retry);
    expect(words.unavailableText).toMatch(/start|запуст|iniciar/i);
  }
  // The console offers it exactly for a failed start: a new round asks for the lane again.
  expect(viewSource).toMatch(/onRetry=\{failed\?\.retry \? onRetry : undefined\}/);
  expect(viewSource).toMatch(/<Missing view=\{view\} onTakeover=\{takeover\} onRetry=\{refresh\}/);
});

test("a failed start carries the server's reason code; only a plain machine code is kept", async () => {
  vi.useFakeTimers();
  const seen: (string | undefined)[] = [];
  for (const reason of ["model_required", "spawn.exit-127", "no spaces allowed", "x".repeat(65), 7]) {
    const request = vi.fn<LiveRequest>(async () => mirror({ state: "unavailable", write: false, connection: undefined, reason }));
    const frames: TerminalFrame[] = [];
    const view = createLiveChannel(request, options)(assignment, "act").attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
    await vi.advanceTimersByTimeAsync(50);
    view.dispose();
    const last = frames.filter((f) => f.type === "mirror").at(-1) as { state: string; screen: { reason?: string } };
    expect(last.state).toBe("unavailable");
    seen.push(last.screen.reason);
  }
  expect(seen).toEqual(["model_required", "spawn.exit-127", undefined, undefined, undefined]);
});

test("a failed start is told by its reason: own words for a known code, a general sentence and the code for the rest", () => {
  const screen = { cols: 80, rows: 24, historyLines: 0, kind: "api" as const, busy: false, write: false };
  for (const language of languages) {
    const w = copy[language];
    expect(failure({ phase: "unavailable", screen: { ...screen, reason: "model_required" } }, w)).toEqual({ text: w.modelRequiredText, retry: false });
    expect(failure({ phase: "unavailable", screen: { ...screen, reason: "spawn_failed" } }, w)).toEqual({ text: w.startFailedText, code: "spawn_failed", retry: true });
    expect(failure({ phase: "unavailable", screen }, w)).toEqual({ text: w.unavailableText, retry: true });
  }
  // Every code fork-f73 sends has its own words, distinct from the general sentence.
  for (const language of languages) {
    const w = copy[language];
    const texts = ["model_required", "assignment_invalid", "cli_missing", "start_failed"].map(
      (reason) => failure({ phase: "unavailable", screen: { ...screen, reason } }, w).text,
    );
    expect(new Set([...texts, w.startFailedText, w.unavailableText]).size, language).toBe(6);
  }
  expect(copy.ru.modelRequiredText).toBe("Модель для этого участника не назначена — назначьте её в карточке экипажа.");
  expect(copy.ru.startFailedText).toBe("Терминал не запустился.");
});

test("a server that does not know start (400 on the field) still shows the console: the same attach goes again without it", async () => {
  vi.useFakeTimers();
  const bodies: Record<string, unknown>[] = [];
  // The installed server refuses unknown fields (`deny_unknown_fields`): `start` is a 400 there.
  const request = vi.fn<LiveRequest>(async (_, body) => {
    bodies.push(body);
    if ("start" in body) throw new ApiError(400, "Invalid request");
    return body.action === "attach" ? mirror({ state: "no-lane", write: false, connection: undefined }) : mirror({ state: "live" });
  });
  const frames: TerminalFrame[] = [];
  const view = createLiveChannel(request, options)(assignment, "act").attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.advanceTimersByTimeAsync(1200);
  view.dispose();
  expect(frames.map((f) => f.type)).not.toContain("refused");
  expect(frames.filter((f) => f.type === "mirror").map((f) => (f as { state: string }).state)).toContain("no-lane");
  const attaches = bodies.filter((b) => b.action === "attach");
  // Asked once with start; from then on this view never sends it again, and keeps looking.
  expect(attaches.filter((b) => "start" in b)).toHaveLength(1);
  expect(attaches.length).toBeGreaterThanOrEqual(3);
});
