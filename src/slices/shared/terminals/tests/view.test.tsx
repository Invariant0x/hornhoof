import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory, ProviderName } from "@contract";
import { LocaleProvider, whyText, whyWords } from "#locale";
import { copy } from "../ui/web/copy";
import { resolve, subscribe, type Phase, type Screen, type TerminalChannel, type TerminalFrame } from "../ui/web/session";
import { wanted } from "../ui/web/size";
import xtermSource from "../ui/web/xterm.ts?raw";
import viewSource from "../ui/web/view.tsx?raw";
import sessionSource from "../ui/web/session.ts?raw";
import liveSource from "../ui/web/live.ts?raw";
import View, { Banner, Details, Missing, Notes, kindName, phaseName, phaseText, withoutScreen, failure, viewOnly } from "../ui/web/view";

const languages = ["en", "ru", "pt-BR"] as const;
const directory: Directory = {
  members: [
    { id: "a", kind: "agent", name: "Alice", role: "Analyst", model: "gpt-5", subscriptionId: "s" },
    { id: "b", kind: "agent", name: "Leo", role: "Engineer", subscriptionId: "s", machineId: "y" },
    { id: "h", kind: "human", name: "Kira", role: "Coordinator" },
  ],
  subscriptions: [
    { id: "s", name: "Project", ownerId: "h", provider: "Codex", enabled: true, machineId: "x", profileId: "confirmed" },
  ],
  machines: ["x", "y"].map((id) => ({ id, name: "Mac " + id, online: true, platform: "macOS" })),
};
const screen: Screen = { write: false, model: "opus", effort: "high" };
const phases: Phase[] = [
  "opening",
  "reconnecting",
  "starting",
  "live",
  "owner-action",
  "paused",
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
    assignment: { memberId: "a" },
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
      if (!["opening", "live", "unavailable"].includes(phase)) expect(text, `${language}/${phase}`).toBeTruthy();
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
  expect(copy.en.refresh).toBe("Reload screen");
  expect(copy.ru.refresh).toBe("Обновить экран");
});

test("a terminal that was not opened says why in the person's words and offers what can help", () => {
  expect(phases.filter(withoutScreen)).toEqual(["unavailable", "denied", "failed"]);
  const missing = (why: string, language: (typeof languages)[number]) =>
    renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Missing view={{ phase: "unavailable", screen: { write: false, why } }} onRetry={vi.fn()} onConnect={vi.fn()} />
      </LocaleProvider>,
    );
  for (const language of languages) {
    const words = copy[language];
    const known = whyWords[language];
    for (const code of Object.keys(known).filter((c) => c !== "unknown")) {
      expect(whyText(known, code), `${language}/${code}`).toBeTruthy();
      expect(failure(code, words, known).code).toBeUndefined();
    }
    expect(missing("downloading", language)).toContain(words.retry);
    expect(missing("no_subscription", language)).not.toContain(words.retry);
    expect(missing("no_subscription", language)).toContain(words.subscriptions);
    expect(failure("spawn_failed", words, known)).toEqual({ text: words.startFailedText, code: "spawn_failed", retry: true });
  }
});

test("'view only' is said of a terminal the server does not let one type into, never while it is not up", () => {
  expect(viewOnly({ phase: "live", screen })).toBe(true);
  expect(viewOnly({ phase: "owner-action", screen })).toBe(true);
  expect(viewOnly({ phase: "live", screen: { write: true } })).toBe(false);
  for (const phase of ["opening", "starting", "paused", "unavailable"] as const) expect(viewOnly({ phase, screen }), phase).toBe(false);
  expect(viewOnly({ phase: "live" })).toBe(false);
});

test("the header names the CLI, model, effort and machine the server reports", () => {
  for (const language of languages) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Details provider="Claude" view={{ phase: "live", screen }} machine="Mac x" />
      </LocaleProvider>,
    );
    expect(html).toContain("Claude Code");
    expect(html).toContain("opus");
    expect(html).toContain("high");
    expect(html).toContain("Mac x");
  }
  expect(renderToStaticMarkup(<Details provider="Claude" view={{ phase: "opening" }} machine="Mac x" />)).toBe("");
  const providers: ProviderName[] = ["Claude", "Codex", "Kimi", "Antigravity", "API", "GLM", "Local model"];
  expect(new Set(providers.map((p) => kindName(p, copy.en))).size).toBe(providers.length);
});

test("no channel is a state: no local shell, no input, no mock", () => {
  const html = renderToStaticMarkup(<View directory={directory} memberId="a" onBack={vi.fn()} onConnect={vi.fn()} />);
  expect(html).toContain(copy.en.noService);
  // Nothing was said about writing: no "view only" claim (TERMINAL-ETA item 2).
  expect(html).not.toContain(copy.en.readOnly);
  expect(html).not.toContain("<input");
  expect(html).not.toContain("<form");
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
  expect(resolve(directory, "h")).toHaveProperty("reason", "agentsOnly");
  expect(resolve(directory, "b")).toHaveProperty("reason", "wrongMachine");
});

test("subscribe: resets on redraw, passes VT bytes untouched and stops when closed", () => {
  const { channel, send, dispose, receive } = fakeChannel();
  const written: string[] = [];
  const views: Phase[] = [];
  const reset = vi.fn();
  const view = subscribe(channel, { cols: 80, rows: 24 }, (d) => written.push(d), (v) => views.push(v.phase), reset);
  view.resize({ cols: 70, rows: 20 });
  expect(send).toHaveBeenCalledExactlyOnceWith({ type: "resize", cols: 70, rows: 20 });
  receive({ type: "mirror", state: "starting", screen });
  const raw = "\x1b[?1049h\x1b[38;5;196mПривет\x1b[0m\x1b]0;title\x07\x1b[6n";
  receive({ type: "data", data: raw });
  expect(written).toEqual([raw]);
  receive({ type: "reconnecting", attempt: 2 });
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

test("the window's size falls back safely", () => {
  expect(wanted(undefined)).toEqual({ cols: 80, rows: 24 });
  expect(wanted({ cols: 1, rows: 0 })).toEqual({ cols: 80, rows: 24 });
  expect(wanted({ cols: 44, rows: 30 })).toEqual({ cols: 44, rows: 30 });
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
  receive({ type: "reconnecting", attempt: 1 });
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
  }
});

test("a reached limit and an ended subscription are said in words, not shown as a question to answer", () => {
  for (const language of languages) {
    const words = copy[language];
    for (const why of ["limit", "account"] as const)
      expect(phaseText("owner-action", words, 1, why, whyWords[language])).toBe(whyWords[language][why]);
  }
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
    expect(phaseName("owner-action", words, "sign_in")).toBe(label);
    expect(phaseText("owner-action", words, 1, "sign_in")).toBe(words.loginNeededText);
    expect(words.loginNeededText).not.toBe(words.ownerActionText);
    for (const kind of ["question", undefined]) {
      expect(phaseName("owner-action", words, kind)).toBe(words.ownerAction);
      expect(phaseText("owner-action", words, 1, kind)).toBe(words.ownerActionText);
    }
    expect(phaseName("live", words, "sign_in")).toBe(words.live);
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
  expect(viewSource).toContain("onSignIn={signedOut(shown, why) ? onSignIn : undefined}");
});

test("the note has its own row above the console and the console fills the rest", () => {
  expect(viewSource.indexOf("<Banner text={note}")).toBeLessThan(viewSource.indexOf("className={styles.view}"));
  // The layout itself is in terminal.module.css, which vitest does not load.
});

test("the header has no empty item and no second separator, with or without a model", () => {
  for (const model of [undefined, "  ", "opus"]) {
    const html = renderToStaticMarkup(
      <Details provider="Claude" view={{ phase: "live", screen: { write: false, model } }} machine="Mac x" />,
    );
    const items = [...html.matchAll(/<span[^>]*>([^<]*)<\/span>/g)].map((m) => m[1]);
    expect(items).toEqual(model?.trim() ? ["Claude Code", "opus", "Mac x"] : ["Claude Code", "Mac x"]);
  }
});

test("while paused, no 'view only' note or waiting spinner replaces the pause banner", () => {
  expect(viewOnly({ phase: "live", screen }, true)).toBe(false);
  expect(viewOnly({ phase: "owner-action", screen }, true)).toBe(false);
  const notes = renderToStaticMarkup(<Notes view={{ phase: "live", screen }} paused={true} changed={false} />);
  expect(notes).not.toContain(copy.en.viewNote);
  const html = renderToStaticMarkup(<View directory={directory} memberId="a" channel={fakeChannel().channel} paused={true} />);
  expect(html).toContain(copy.en.pausedText);
  expect(html).not.toContain(copy.en.waitingBytes);
  expect(html).not.toContain(copy.en.readOnly);
});
