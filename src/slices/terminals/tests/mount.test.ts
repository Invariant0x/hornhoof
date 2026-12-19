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
let resets = 0;
const sizes: [number, number][] = [];
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    options: Record<string, unknown> = {};
    textarea = { setAttribute() {}, readOnly: false, tabIndex: 0 };
    element = { remove() {} };
    constructor(options: Record<string, unknown>) {
      this.options = { ...options };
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
    hasSelection() {
      return false;
    }
    dispose() {}
  },
}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { proposeDimensions() { return { cols: 80, rows: 24 }; } } }));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

afterEach(() => {
  vi.unstubAllGlobals();
  written.length = 0;
  sizes.length = 0;
  resets = 0;
});

test("real TUI frames reach the emulator byte for byte, with the server's size and a reset on redraw", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("document", { fonts: undefined });
  vi.stubGlobal("requestAnimationFrame", () => 0);
  const { mount } = await import("../ui/web/xterm");
  let receive!: (f: TerminalFrame) => void;
  const channel: TerminalChannel = {
    activation: "1",
    assignment: { memberId: "a", ownerId: "h", subscriptionId: "s", machineId: "x", provider: "claude", profileId: "p" },
    attach: (_, listener) => {
      receive = listener;
      return { send() {}, dispose() {} };
    },
  };
  const parent = { clientWidth: 900, clientHeight: 500 } as HTMLElement;
  const views: string[] = [];
  const view = mount(parent, (v) => views.push(v.phase), channel);
  const screen = { cols: 132, rows: 40, historyLines: 4000, kind: "claude" as const, busy: true };
  receive({ type: "mirror", state: "live", screen });
  for (const data of frames) receive({ type: "data", data });
  expect(written).toEqual(frames);
  expect(written.join("")).toBe(frames.join(""));
  expect(sizes).toEqual([[132, 40]]);
  expect(view.size()).toEqual({ cols: 132, rows: 40, scrollback: 4040 });
  receive({ type: "reconnecting", attempt: 1, delayMs: 100 });
  receive({ type: "reset" });
  receive({ type: "mirror", state: "live", screen: { ...screen, cols: 100 } });
  expect(resets).toBe(1);
  expect(sizes.at(-1)).toEqual([100, 40]);
  expect(views).toEqual(["live", "reconnecting", "live"]);
  view.dispose();
  receive({ type: "data", data: "late" });
  expect(written).toEqual(frames);
});
