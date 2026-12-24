import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { subscribe, type Size, type TerminalChannel, type View } from "./session";
import { decoder, mouseFree } from "./text";
import { keepBottom } from "./bottom";
import { personGate, watchPaste, watchPerson } from "./person";
import { scrollbackFor, wanted } from "./size";

export type MountOptions = Readonly<{
  takeover?: boolean;
  onOutput?: () => void;
}>;

export function mount(
  parent: HTMLElement,
  report: (view: View) => void,
  channel: TerminalChannel,
  options?: MountOptions,
) {
  const fontSize = () => (parent.clientWidth < 480 ? 13 : 15);
  const term = new Terminal({
    // VT bytes are shown as they are: no end-of-line rewriting, no wrapping tricks.
    convertEol: false,
    fontFamily: 'Menlo, Monaco, "DejaVu Sans Mono", monospace',
    fontSize: fontSize(),
    lineHeight: 1,
    cursorStyle: "bar",
    cursorWidth: 2,
    cursorBlink: false,
    scrollback: 1000,
    disableStdin: true,
    macOptionClickForcesSelection: true,
    theme: {
      background: "#081420",
      foreground: "#d9e6f2",
      cursor: "#9ae7ff",
      selectionBackground: "#365d75",
      selectionForeground: "#f1fcff",
      brightBlack: "#8eaec3",
      brightCyan: "#92e3ff",
      brightGreen: "#77e1bb",
      brightYellow: "#ffc489",
      brightWhite: "#f2f8ff",
    },
  });
  let disposed = false;
  const fitter = new FitAddon();
  term.loadAddon(fitter);
  // Only keys, paste, composition and the mouse by the person count as typing. Marked on the container
  // in capture, before term.open(): xterm emits arrows, Enter and Esc from its own keydown on the textarea.
  const gate = personGate();
  const bottom = keepBottom(parent, () => term.scrollToBottom());
  const unwatch = watchPerson(parent, (event) => {
    gate.mark();
    bottom.person(event);
  });
  const unpaste = watchPaste(parent, (text) => {
    if (!disposed && typing) remote?.paste(text);
  });
  term.open(parent);
  // Typing is off until the server says this viewer may type (the local owner); the emulator's own
  // answers to the CLI's queries (cursor position, device attributes) never go back.
  // Without typing the wheel and the selection stay with the viewer, whatever the CLI asks of the mouse.
  const free = mouseFree();
  let typing = true;
  // The console takes the keys as soon as it may, on opening and after a reload: once, never from a field
  // the person went to later.
  let focused = false;
  function allowTyping(on: boolean) {
    if (on === typing) return;
    typing = on;
    free.reset();
    term.options.disableStdin = !on;
    term.textarea?.setAttribute("aria-readonly", on ? "false" : "true");
    if (term.textarea) {
      term.textarea.readOnly = !on;
      term.textarea.tabIndex = on ? 0 : -1;
    }
    if (on && !focused) {
      focused = true;
      term.focus();
    }
  }
  allowTyping(false);

  const size = () => wanted(fitter.proposeDimensions());
  let remote: ReturnType<typeof subscribe> | undefined;
  let shown: Size | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  // Draw exactly what the server confirmed, and keep the history reachable.
  function confirm(view: View) {
    const screen = view.screen;
    if (screen) {
      const scrollback = scrollbackFor(screen.historyLines, screen.rows);
      if (term.options.scrollback !== scrollback) term.options.scrollback = scrollback;
      if (term.cols !== screen.cols || term.rows !== screen.rows) term.resize(screen.cols, screen.rows);
      shown = { cols: screen.cols, rows: screen.rows };
    }
    allowTyping(view.typing === true);
    report(view);
  }
  function propose() {
    if (disposed) return;
    const next = size();
    if (!shown || next.cols !== shown.cols || next.rows !== shown.rows) remote?.resize(next);
  }
  function layout() {
    if (disposed || !parent.clientWidth || !parent.clientHeight) return;
    const px = fontSize();
    if (term.options.fontSize !== px) term.options.fontSize = px;
    clearTimeout(timer);
    timer = setTimeout(propose, 150);
  }

  const visibleText = decoder();
  let reportedOutput = false;
  const write = (s: string) => {
    if (disposed) return;
    // Typing is on: the console behaves as a full terminal and the CLI's mouse modes stay.
    term.write(typing ? s : free(s));
    if (!reportedOutput && options?.onOutput && visibleText(s).trim().length > 0) {
      reportedOutput = true;
      options.onOutput();
    }
  };
  try {
    remote = subscribe(
      channel,
      size(),
      write,
      confirm,
      () => {
        free.reset();
        if (disposed) return;
        term.reset();
        bottom.redrawn();
      },
      options?.takeover ? { takeover: true } : undefined,
    );
  } catch {
    report({ phase: "failed" });
  }
  term.onData((data) => {
    if (disposed || !typing || !gate.accept()) return;
    remote?.type(data);
  });
  const observer = new ResizeObserver(layout);
  observer.observe(parent);
  void document.fonts?.ready.then(layout);

  return {
    /** Current emulator size, for inspection. */
    size: () => ({ cols: term.cols, rows: term.rows, scrollback: term.options.scrollback ?? 0 }),
    dispose() {
      if (disposed) return;
      disposed = true;
      clearTimeout(timer);
      gate.dispose();
      unwatch();
      unpaste();
      bottom.dispose();
      observer.disconnect();
      term.element?.remove();
      // xterm 5.5 has a pending scroll-frame callback and an independent
      // pixel-density observer after close. Release both as in V2.
      const core = term as Terminal & {
        _core?: {
          _coreBrowserService?: {
            _screenDprMonitor?: { dispose?: () => void };
          };
        };
      };
      const density = core._core?._coreBrowserService?._screenDprMonitor;
      requestAnimationFrame(() =>
        setTimeout(() => {
          term.dispose();
          density?.dispose?.();
        }),
      );
      remote?.dispose();
    },
  };
}
