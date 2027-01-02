import { afterEach, expect, test, vi } from "vitest";
import type { TerminalChannel, TerminalFrame } from "../ui/web/session";

// Frames captured from native TUIs (Claude Code, Codex, OpenCode style): alternate
// screen, 256-colour and truecolor SGR, Cyrillic and CJK, absolute cursor moves,
// scroll regions, erase, cursor hide/show, synchronized output and a box drawing.
const frames = [
  "\x1b[?1049h\x1b[?25l\x1b[?2026h\x1b[2J\x1b[H\x1b[38;5;208m╭──────────────╮\x1b[0m\r\n\x1b[38;5;208m│\x1b[0m \x1b[1;38;2;122;162;247mПривет, мир\x1b[0m \x1b[38;5;208m│\x1b[0m\r\n\x1b[38;5;208m╰──────────────╯\x1b[0m\x1b[?2026l",
  "\x1b[5;1H\x1b[2K\x1b[48;5;236m\x1b[38;5;252m > Сделай отчёт · 你好 ✔\x1b[K\x1b[0m\x1b[5;22H\x1b[?25h",
  "\x1b[1;24r\x1b[24;1H\r\n\x1b[7m нет ответа \x1b[27m\x1b[s\x1b[10;10H\x1b[u\x1b[?1049l\x1b7\x1b8\x1b[6n",
];

const written: string[] = [];
/** What mount() listens to on the console's container: name → [listener, capture]. */
const listeners = new Map<string, () => void>();
const captures = new Map<string, boolean>();
/** What mount() itself added on xterm's textarea (xterm's own listeners are not in the fake). */
const onTextarea: string[] = [];
function host() {
  return {
    clientWidth: 900,
    clientHeight: 500,
    addEventListener: (name: string, fn: () => void, capture?: boolean) => {
      listeners.set(name, fn);
      captures.set(name, capture === true);
    },
    removeEventListener: (name: string) => {
      listeners.delete(name);
      captures.delete(name);
    },
  } as unknown as HTMLElement;
}
let dataHandler: ((d: string) => void) | undefined;
const terms: { options: Record<string, unknown>; textarea: { readOnly: boolean; tabIndex: number } }[] = [];
const lastTerm = () => terms.at(-1)!;
let resets = 0;
let focuses = 0;
const sizes: [number, number][] = [];
/** What fits the window now. */
const fitting = { cols: 80, rows: 24 };
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    options: Record<string, unknown> = {};
    textarea = {
      setAttribute() {},
      readOnly: false,
      tabIndex: 0,
      addEventListener(name: string) {
        onTextarea.push(name);
      },
    };
    onData(fn: (d: string) => void) {
      dataHandler = fn;
    }
    element = { remove() {} };
    constructor(options: Record<string, unknown>) {
      this.options = { ...options };
      terms.push(this);
    }
    focus() {
      focuses += 1;
    }
    loadAddon() {}
    open() {}
    write(data: string) {
      written.push(data);
    }
    reset() {
      resets += 1;
    }
    resize(cols: number, rows: number) {
      this.cols = cols;
      this.rows = rows;
      sizes.push([cols, rows]);
    }
    dispose() {}
  },
}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { proposeDimensions() { return { ...fitting }; } } }));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

afterEach(() => {
  vi.unstubAllGlobals();
  written.length = 0;
  listeners.clear();
  captures.clear();
  onTextarea.length = 0;
  dataHandler = undefined;
  sizes.length = 0;
  resets = 0;
  focuses = 0;
});

test("real TUI frames reach the emulator byte for byte, in a window of its own size, with a reset on redraw", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send() {}, dispose() {} };
    },
  };
  const parent = host();
  const views: string[] = [];
  const view = mount(parent, (v) => views.push(v.phase), channel);
  const screen = { write: false };
  receive({ type: "mirror", state: "live", screen });
  for (const data of frames) receive({ type: "data", data });
  expect(written).toEqual(frames);
  expect(written.join("")).toBe(frames.join(""));
  // The emulator takes the size of its window and keeps the core's whole history.
  expect(sizes).toEqual([[80, 24]]);
  expect(view.size()).toEqual({ cols: 80, rows: 24, scrollback: 10_000 });
  receive({ type: "reconnecting", attempt: 1 });
  receive({ type: "reset" });
  receive({ type: "mirror", state: "live", screen });
  expect(resets).toBe(1);
  expect(views).toEqual(["live", "reconnecting", "live"]);
  view.dispose();
  receive({ type: "data", data: "late" });
  expect(written).toEqual(frames);
});

test("F66: a CLI that asks for mouse tracking reaches the emulator without it, the rest byte for byte", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send() {}, dispose() {} };
    },
  };
  const view = mount(host(), () => {}, channel);
  receive({ type: "mirror", state: "live", screen: { write: false } });
  for (const data of ["\x1b[?1049h\x1b[?1000;1006h", "Привет\x1b[?10", "02h\x1b[?2004h", "\x1b[?1006l"]) receive({ type: "data", data });
  expect(written.join("")).toBe("\x1b[?1049hПривет\x1b[?2004h");
  view.dispose();
});

// xterm ignores text a keyboard inserts without a key (emoji, dictation, a phone's suggestion) in its screen
// reader mode: it never reaches onData.
test("F66: the emulator takes inserted text too", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  const view = mount(host(), () => {}, { assignment: { memberId: "a" }, attach: () => ({ send() {}, dispose() {} }) });
  expect(lastTerm().options.screenReaderMode).toBeFalsy();
  view.dispose();
});

test("F66: keys typed by the owner reach the channel as they are; the emulator's own answers and a viewer who may not type send nothing", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const sent: unknown[] = [];
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send: (f) => sent.push(f), dispose() {} };
    },
  };
  const views: (boolean | undefined)[] = [];
  const view = mount(host(), (v) => views.push(v.typing), channel);
  // Keys are marked on the container in capture, before xterm's own keydown on its textarea emits them.
  for (const name of ["keydown", "keypress", "beforeinput", "input", "paste", "compositionend"]) expect(captures.get(name), name).toBe(true);
  expect(onTextarea).toEqual([]);
  const screen = { write: false };
  // A viewer the server does not allow: stdin stays off and nothing goes.
  receive({ type: "mirror", state: "live", screen: { ...screen, write: false } });
  expect(lastTerm().options.disableStdin).toBe(true);
  expect(lastTerm().textarea.readOnly).toBe(true);
  listeners.get("keydown")!();
  dataHandler!("x");
  expect(sent).toEqual([]);
  // The owner: the same console now takes keys.
  receive({ type: "mirror", state: "live", screen: { ...screen, write: true } });
  expect(lastTerm().options.disableStdin).toBe(false);
  expect(lastTerm().textarea.readOnly).toBe(false);
  expect(views.at(-1)).toBe(true);
  // An answer of the emulator to a query of the CLI is not typing (no key just before it).
  vi.advanceTimersByTime(100);
  dataHandler!("\x1b[1;1R");
  expect(sent).toEqual([]);
  for (const key of ["\r", "\x1b[A", "\x03", "Привет"]) {
    listeners.get("keydown")!();
    dataHandler!(key);
    vi.advanceTimersByTime(100);
  }
  expect(sent).toEqual(["\r", "\x1b[A", "\x03", "Привет"].map((data) => ({ type: "input", data })));
  // No state takes the keys away, only a refusal of the server.
  for (const state of ["starting", "owner-action", "reconnecting", "stopped"] as const) {
    receive({ type: "mirror", state, screen: { ...screen, write: true } });
    expect(lastTerm().options.disableStdin, state).toBe(false);
  }
  receive({ type: "input", state: "denied" });
  expect(lastTerm().options.disableStdin).toBe(true);
  vi.advanceTimersByTime(100);
  listeners.get("keydown")!();
  dataHandler!("z");
  expect(sent.length).toBe(4);
  view.dispose();
  // Nothing of ours stays on the container after closing.
  expect([...listeners.keys()]).toEqual([]);
  vi.useRealTimers();
});

test("F66: with typing on the CLI's mouse modes reach the emulator and its mouse reports go back as input; without typing they are filtered", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const sent: unknown[] = [];
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send: (f) => sent.push(f), dispose() {} };
    },
  };
  const pointer = new Map<string, () => void>();
  const parent = {
    clientWidth: 900,
    clientHeight: 500,
    addEventListener: (n: string, fn: () => void) => pointer.set(n, fn),
    removeEventListener: (n: string) => pointer.delete(n),
  } as unknown as HTMLElement;
  const view = mount(parent, () => {}, channel);
  const screen = { write: false };
  const modes = "\x1b[?1000;1006h";
  receive({ type: "mirror", state: "live", screen: { ...screen, write: false } });
  receive({ type: "data", data: "a" + modes });
  expect(written.at(-1)).toBe("a");
  receive({ type: "mirror", state: "live", screen: { ...screen, write: true } });
  receive({ type: "data", data: "b" + modes });
  expect(written.at(-1)).toBe("b" + modes);
  // A click the CLI asked to hear about is reported as typed input.
  pointer.get("mousedown")!();
  dataHandler!("\x1b[<0;5;5M");
  expect(sent).toEqual([{ type: "input", data: "\x1b[<0;5;5M" }]);
  view.dispose();
  expect(pointer.size).toBe(0);
  vi.useRealTimers();
});

test("F66: a paste of several lines or with control characters is taken before the emulator; one line is left to it", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const sent: unknown[] = [];
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send: (f) => sent.push(f), dispose() {} };
    },
  };
  const view = mount(host(), () => {}, channel);
  const screen = { write: false };
  const paste = (text: string) => {
    const taken: string[] = [];
    const event = {
      clipboardData: { getData: (type: string) => (type === "text/plain" ? text : "") },
      preventDefault: () => taken.push("default"),
      stopPropagation: () => taken.push("propagation"),
    };
    (listeners.get("paste") as unknown as (e: unknown) => void)(event);
    return taken;
  };
  const both = ["default", "propagation"];
  // A viewer who may not type: a multiline paste reaches neither the emulator nor the channel.
  receive({ type: "mirror", state: "live", screen: { ...screen, write: false } });
  expect(paste("a\nb")).toEqual(both);
  expect(sent).toEqual([]);
  receive({ type: "mirror", state: "live", screen: { ...screen, write: true } });
  const marked = ["a\nb", "a\r\nb", "tab\there", "esc\x1b[31m", "line\u2028two", "end\r"];
  for (const text of marked) expect(paste(text), JSON.stringify(text)).toEqual(both);
  // Each goes between the marks of a paste, its line breaks as Enter, and cannot close the marks itself.
  expect(sent).toEqual(
    marked.map((text) => ({ type: "input", data: "\x1b[200~" + text.replaceAll(/\r?\n/g, "\r").replaceAll("\x1b", "") + "\x1b[201~" })),
  );
  sent.length = 0;
  // A mark nested in a mark would make a new one: no escape of the clipboard gets through.
  paste("a\x1b[2\x1b[201~01~rm\nb");
  expect(sent).toEqual([{ type: "input", data: "\x1b[200~a[2[201~01~rm\rb\x1b[201~" }]);
  expect(paste("git status --short Привет 😀")).toEqual([]);
  expect(paste("")).toEqual([]);
  expect(sent).toHaveLength(1);
  expect(captures.get("paste")).toBe(true);
  view.dispose();
  expect([...listeners.keys()]).toEqual([]);
});

test("the console takes the focus once, when keys may first go to it", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send() {}, dispose() {} };
    },
  };
  const view = mount(host(), () => {}, channel);
  const screen = { write: true };
  expect(focuses).toBe(0);
  receive({ type: "mirror", state: "live", screen });
  receive({ type: "mirror", state: "paused", screen });
  receive({ type: "mirror", state: "live", screen });
  expect(focuses).toBe(1);
  view.dispose();
});

test("a changed window resizes the emulator at once and tells the server; a dropped file's path is typed where one may type", async () => {
  vi.useFakeTimers();
  let resized!: () => void;
  vi.stubGlobal("ResizeObserver", class { constructor(fn: () => void) { resized = fn; } observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const asked: unknown[] = [];
  const channel: TerminalChannel = {
    assignment: { memberId: "a" },
    attach: (_, listener) => {
      receive = listener;
      return { send: (frame) => void asked.push(frame), dispose() {} };
    },
  };
  const view = mount(host(), () => {}, channel);
  receive({ type: "mirror", state: "live", screen: { write: false } });
  view.type("/work/files/a.png ");
  for (const cols of [100, 80]) {
    fitting.cols = cols;
    resized();
    await vi.advanceTimersByTimeAsync(200);
    expect(sizes.at(-1)).toEqual([cols, 24]);
  }
  expect(asked).toEqual([{ type: "resize", cols: 100, rows: 24 }, { type: "resize", cols: 80, rows: 24 }]);
  receive({ type: "mirror", state: "live", screen: { write: true } });
  view.type("/work/files/a.png ");
  expect(asked.at(-1)).toEqual({ type: "input", data: "/work/files/a.png " });
  view.dispose();
  vi.useRealTimers();
});
