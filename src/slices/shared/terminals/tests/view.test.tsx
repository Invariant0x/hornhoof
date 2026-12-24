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
import View, { Banner, Details, Missing, Notes, Unavailable, kindName, phaseName, phaseText, withoutScreen, failure } from "../ui/web/view";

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
  expect(copy.en.refresh).toBe("Reload screen");
  expect(copy.ru.refresh).toBe("Обновить экран");
});

test("the states without a console show a message and the right button, never a screen", () => {
  expect(phases.filter(withoutScreen)).toEqual(["busy-elsewhere", "revoked", "stopped", "unavailable", "denied", "failed"]);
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
  // Nothing was said about writing: no "view only" claim (TERMINAL-ETA п.2).
  expect(html).not.toContain(copy.en.readOnly);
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

test("lost typing is told under the console until keys arrive again, in three languages; a refusal speaks instead", () => {
  const { channel, receive } = fakeChannel();
  const seen: (boolean | undefined)[] = [];
  subscribe(channel, { cols: 80, rows: 24 }, () => {}, (v) => seen.push(v.lost), () => {});
  const writable = { ...screen, write: true };
  receive({ type: "mirror", state: "live", screen: writable });
  receive({ type: "input", state: "lost" });
  // A new attach after a dropped link does not hide the fact that keys were lost.
  receive({ type: "reconnecting", attempt: 1, delayMs: 100 });
  receive({ type: "mirror", state: "live", screen: writable });
  receive({ type: "input", state: "delivered" });
  expect(seen).toEqual([undefined, true, true, true, undefined]);

  for (const locale of languages) {
    const notes = (lost: boolean, typing: boolean) =>
      renderToStaticMarkup(
        <LocaleProvider initial={locale}>
          <Notes view={{ phase: "live", screen: writable, typing, lost }} paused={false} changed={false} />
        </LocaleProvider>,
      );
    expect(notes(true, true)).toContain(copy[locale].lostInputText);
    expect(notes(false, true)).not.toContain(copy[locale].lostInputText);
    // Refused typing is its own sentence; two explanations are never shown at once.
    expect(notes(true, false)).toContain(copy[locale].deniedInputText);
    expect(notes(true, false)).not.toContain(copy[locale].lostInputText);
    // F45: at the subscription threshold the sentence says so, not that keys were lost.
    const limited = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <Notes view={{ phase: "live", screen: writable, typing: true, limited: true }} paused={false} changed={false} />
      </LocaleProvider>,
    );
    expect(limited).toContain(copy[locale].limitInputText.replaceAll("'", "&#x27;"));
    expect(limited).not.toContain(copy[locale].lostInputText);
  }
});

test("F45: an agent assigned to another machine is told so in three languages, without the code or a retry", () => {
  const unavailable = { phase: "unavailable", screen: { ...screen, reason: "other_machine" } } as const;
  for (const locale of languages) {
    const said = failure(unavailable, copy[locale]);
    expect(said).toEqual({ text: copy[locale].otherMachineText, retry: false });
    expect(copy[locale].otherMachineText).not.toBe(copy[locale].startFailedText);
    expect(said.text).toBeTruthy();
  }
});

test("F66: a connection with no terminal is told so, with the way to subscriptions and no takeover or retry", () => {
  const missing = (view: Parameters<typeof Missing>[0]["view"]) =>
    renderToStaticMarkup(<Missing view={view} onTakeover={vi.fn()} onRetry={vi.fn()} onConnect={vi.fn()} />);
  const none = { phase: "unavailable", screen: { ...screen, reason: "profile_not_supported" } } as const;
  for (const locale of languages) {
    expect(failure(none, copy[locale])).toEqual({ text: copy[locale].profileNotSupportedText, retry: false });
    expect(copy[locale].profileNotSupportedText).toBeTruthy();
    expect(copy[locale].profileNotSupportedText).not.toBe(copy[locale].busyElsewhereText);
  }
  const html = missing(none);
  expect(html).toContain(copy.en.profileNotSupportedText);
  expect(html).toContain(copy.en.subscriptions);
  expect(html).not.toContain(copy.en.takeover);
  expect(html).not.toContain(copy.en.retry);
  expect(missing({ phase: "busy-elsewhere", screen })).toContain(copy.en.takeover);
});

test("a CLI whose sign-in ended says so instead of asking for an answer", () => {
  const expected = {
    en: ["Sign-in needed", "Sign in again"],
    ru: ["Нужен вход", "Войти заново"],
    "pt-BR": ["Login necessário", "Entrar novamente"],
  } as const;
  for (const language of languages) {
    const words = copy[language];
    const [label, button] = expected[language];
    expect(phaseName("owner-action", words, "login")).toBe(label);
    expect(phaseText("owner-action", words, 1, "login")).toBe(words.loginNeededText);
    expect(words.loginNeededText).not.toBe(words.ownerActionText);
    for (const kind of ["terms", "trust", "other", undefined]) {
      expect(phaseName("owner-action", words, kind)).toBe(words.ownerAction);
      expect(phaseText("owner-action", words, 1, kind)).toBe(words.ownerActionText);
    }
    expect(phaseName("live", words, "login")).toBe(words.live);
    const banner = (onSignIn?: () => void) =>
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <Banner text={words.loginNeededText} onSignIn={onSignIn} />
        </LocaleProvider>,
      );
    expect(banner(() => undefined)).toContain(button);
    expect(banner()).not.toContain("<button");
    expect(banner()).toContain(words.loginNeededText);
  }
  expect(copy.ru.loginNeededText).toBe(
    "Вход в подписку истёк.",
  );
  expect(viewSource).toContain("onSignIn={signedOut(shown, action) ? onSignIn : undefined}");
});

test("the note has its own row above the console and the console fills the rest", () => {
  expect(viewSource.indexOf("<Banner text={note}")).toBeLessThan(viewSource.indexOf("className={styles.view}"));
  // The layout itself is in terminal.module.css, which vitest does not load.
});

test("the header has no empty item and no second separator, with or without a model", () => {
  for (const model of [undefined, "  ", "opus"]) {
    const html = renderToStaticMarkup(
      <Details view={{ phase: "live", screen: { ...screen, model, effort: undefined } }} machine="Mac x" />,
    );
    const items = [...html.matchAll(/<span[^>]*>([^<]*)<\/span>/g)].map((m) => m[1]);
    expect(items).toEqual(model?.trim() ? ["Claude Code", "opus", "Mac x"] : ["Claude Code", "Mac x"]);
  }
});
