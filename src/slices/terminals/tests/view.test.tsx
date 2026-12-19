import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory, TerminalLaneKind } from "@contract";
import { LocaleProvider } from "#locale";
import { copy } from "../ui/web/copy";
import { resolve, subscribe, type Phase, type Screen, type TerminalChannel, type TerminalFrame } from "../ui/web/session";
import { scrollbackFor, wanted } from "../ui/web/size";
import xtermSource from "../ui/web/xterm.ts?raw";
import viewSource from "../ui/web/view.tsx?raw";
import sessionSource from "../ui/web/session.ts?raw";
import liveSource from "../ui/web/live.ts?raw";
import View, { Details, Unavailable, kindName, phaseName, phaseText, withoutScreen } from "../ui/web/view";

const languages = ["en", "ru", "pt-BR"] as const;
const directory: Directory = {
  members: [
    { id: "a", kind: "agent", name: "Alice", role: "Analyst", model: "gpt-5", subscriptionId: "s" },
    { id: "b", kind: "agent", name: "Leo", role: "Engineer", subscriptionId: "s", machineId: "y" },
    { id: "h", kind: "human", name: "Kira", role: "Coordinator" },
  ],
  subscriptions: [
    { id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "confirmed" },
  ],
  machines: ["x", "y"].map((id) => ({ id, name: "Mac " + id, online: true, platform: "macOS" })),
};
const screen: Screen = { cols: 120, rows: 36, historyLines: 300, kind: "claude", model: "opus", effort: "high", machineId: "x", busy: false };
const phases: Phase[] = [
  "opening",
  "reconnecting",
  "starting",
  "live",
  "no-lane",
  "busy-elsewhere",
  "paused",
  "revoked",
  "stopped",
  "unavailable",
  "denied",
  "failed",
];

function fakeChannel() {
  const send = vi.fn(),
    dispose = vi.fn();
  let receive!: (f: TerminalFrame) => void;
  const channel: TerminalChannel = {
    activation: "1",
    assignment: { memberId: "a", ownerId: "h", subscriptionId: "s", machineId: "x", provider: "codex", profileId: "confirmed" },
    attach: (_, listener) => {
      receive = listener;
      return { send, dispose };
    },
  };
  return { channel, send, dispose, receive: (f: TerminalFrame) => receive(f) };
}

test("every state has its own name and sentence in English, Russian and Portuguese", () => {
  const names = new Set<string>();
  for (const language of languages) {
    const words = copy[language];
    for (const phase of phases) {
      const name = phaseName(phase, words);
      expect(name, `${language}/${phase}`).toBeTruthy();
      names.add(language + name);
      const text = phaseText(phase, words, 3);
      if (!["opening", "live"].includes(phase)) expect(text, `${language}/${phase}`).toBeTruthy();
    }
    expect(phaseText("reconnecting", words, 3)).toContain("3");
    expect(phaseText("reconnecting", words, 3)).not.toContain("{n}");
  }
  // No state is called the same as another in one language, and nothing is left in English elsewhere.
  for (const language of ["ru", "pt-BR"] as const) {
    for (const phase of phases) {
      if (phase === "failed" || phase === "live") continue;
      const own = phaseText(phase, copy[language]);
      if (own) expect(own, `${language}/${phase}`).not.toBe(phaseText(phase, copy.en));
    }
    expect(phaseName("unavailable", copy[language])).not.toBe(phaseName("unavailable", copy.en));
  }
  for (const phase of phases) if (phaseText(phase, copy.ru)) expect(phaseText(phase, copy.ru)).toMatch(/[А-Яа-яЁё]/);
  expect(copy.ru.takeover).toBe("Перехватить");
  expect(copy.en.refresh).toBe("Refresh");
  expect(copy.ru.refresh).toBe("Обновить");
});

test("the states without a console show a message and the right button, never a screen", () => {
  expect(phases.filter(withoutScreen)).toEqual(["no-lane", "busy-elsewhere", "revoked", "stopped", "unavailable", "denied", "failed"]);
  for (const language of languages) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Unavailable reason={phaseText("busy-elsewhere", copy[language])!} onTakeover={vi.fn()} onConnect={vi.fn()} />
      </LocaleProvider>,
    );
    expect(html).toContain(copy[language].busyElsewhereText);
    expect(html).toContain(copy[language].takeover);
    expect(html).toContain(copy[language].subscriptions);
  }
});

test("the header names the CLI, model, effort and machine the server reports", () => {
  for (const language of languages) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Details view={{ phase: "live", screen }} machine="Mac x" />
      </LocaleProvider>,
    );
    expect(html).toContain("Claude Code");
    expect(html).toContain("opus");
    expect(html).toContain("high");
    expect(html).toContain("Mac x");
  }
  expect(renderToStaticMarkup(<Details view={{ phase: "opening" }} machine="Mac x" />)).toBe("");
  const kinds: TerminalLaneKind[] = ["plan", "claude", "kimi", "antigravity", "api", "glm", "custom_api", "local_model"];
  expect(new Set(kinds.map((k) => kindName(k, copy.en))).size).toBe(kinds.length);
});

test("no channel is a state: no local shell, no input, no mock", () => {
  const html = renderToStaticMarkup(<View directory={directory} memberId="a" onBack={vi.fn()} onConnect={vi.fn()} />);
  expect(html).toContain(copy.en.noService);
  expect(html).toContain(copy.en.readOnly);
  expect(html).not.toContain("<input");
  expect(html).not.toContain("<form");
  expect(Object.keys(import.meta.glob("./conversation.ts"))).toEqual([]);
  for (const [file, source] of Object.entries({ viewSource, xtermSource, sessionSource, liveSource }))
    expect(source, file).not.toMatch(/conversation|vtSanitizer|disableStdin: false|\bask\b/);
  const next = structuredClone(directory);
  next.machines[0]!.online = false;
  for (const language of ["ru", "pt-BR"] as const) {
    const screenText = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View directory={next} memberId="a" />
      </LocaleProvider>,
    );
    expect(screenText).toContain(copy[language].offline);
  }
});

test("identity: only the agent's own subscription, profile and machine; viewing is read-only", () => {
  const { channel } = fakeChannel();
  expect(resolve(directory, "a", channel)).not.toHaveProperty("reason");
  expect(resolve(directory, "a", { ...channel, assignment: { ...channel.assignment, profileId: "other" } })).toHaveProperty("reason", "mismatch");
  expect(resolve(directory, "a", { ...channel, assignment: { ...channel.assignment, profileId: undefined } })).toHaveProperty("reason", "mismatch");
  expect(resolve(directory, "h")).toHaveProperty("reason", "agentsOnly");
  expect(resolve(directory, "b")).toHaveProperty("reason", "wrongMachine");
});

test("subscribe: waits for the mirror, resets on redraw, passes VT bytes untouched and stops when closed", () => {
  const { channel, send, dispose, receive } = fakeChannel();
  const written: string[] = [];
  const views: Phase[] = [];
  const reset = vi.fn();
  const view = subscribe(channel, { cols: 80, rows: 24 }, (d) => written.push(d), (v) => views.push(v.phase), reset);
  receive({ type: "data", data: "early" });
  view.resize({ cols: 70, rows: 20 });
  expect(written).toEqual([]);
  expect(send).not.toHaveBeenCalled();
  receive({ type: "mirror", state: "starting", screen });
  // The size asked for while connecting goes out once the lane answers.
  expect(send).toHaveBeenCalledExactlyOnceWith({ type: "resize", cols: 70, rows: 20 });
  const raw = "\x1b[?1049h\x1b[38;5;196mПривет\x1b[0m\x1b]0;title\x07\x1b[6n";
  receive({ type: "data", data: raw });
  expect(written).toEqual([raw]);
  receive({ type: "reconnecting", attempt: 2, delayMs: 200 });
  receive({ type: "reset" });
  receive({ type: "mirror", state: "live", screen });
  expect(reset).toHaveBeenCalledOnce();
  expect(views).toEqual(["starting", "reconnecting", "live"]);
  receive({ type: "refused" });
  expect(views.at(-1)).toBe("denied");
  expect(dispose).toHaveBeenCalledOnce();
  receive({ type: "data", data: "late" });
  expect(written).toEqual([raw]);
});

test("scrollback reaches the whole history, up to 10000 lines, and the window falls back safely", () => {
  expect(scrollbackFor(300, 36)).toBeGreaterThanOrEqual(300);
  expect(scrollbackFor(5000, 36)).toBeGreaterThanOrEqual(5000);
  expect(scrollbackFor(10000, 36)).toBe(10000);
  expect(scrollbackFor(50000, 36)).toBe(10000);
  expect(scrollbackFor(0, 24)).toBeGreaterThanOrEqual(1000);
  expect(wanted(undefined)).toEqual({ cols: 80, rows: 24 });
  expect(wanted({ cols: 1, rows: 0 })).toEqual({ cols: 80, rows: 24 });
  expect(wanted({ cols: 44, rows: 30 })).toEqual({ cols: 44, rows: 30 });
});

test("the emulator is sized to exactly what the server confirmed, without rewriting lines", () => {
  expect(xtermSource).toContain("term.resize(screen.cols, screen.rows)");
  expect(xtermSource).toContain("convertEol: false");
});
