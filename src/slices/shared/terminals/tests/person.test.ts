import { afterEach, expect, test, vi } from "vitest";
import { personEvents, personGate, watchPerson } from "../ui/web/person";

/** A node of a tiny DOM with standard dispatch: capture from the root down to the parent,
 * then the target's own listeners in the order they were added, then bubble back up. */
class Node {
  readonly listeners: { type: string; fn: () => void; capture: boolean }[] = [];
  constructor(readonly parent?: Node) {}
  addEventListener(type: string, fn: () => void, capture?: boolean | AddEventListenerOptions) {
    this.listeners.push({ type, fn, capture: capture === true });
  }
  removeEventListener(type: string, fn: () => void, capture?: boolean | EventListenerOptions) {
    const at = this.listeners.findIndex((l) => l.type === type && l.fn === fn && l.capture === (capture === true));
    if (at >= 0) this.listeners.splice(at, 1);
  }
  dispatch(type: string) {
    const path: Node[] = [];
    for (let node: Node | undefined = this.parent; node; node = node.parent) path.unshift(node);
    for (const node of path) for (const l of node.listeners.slice()) if (l.type === type && l.capture) l.fn();
    for (const l of this.listeners.slice()) if (l.type === type) l.fn();
    for (const node of path.slice().reverse()) for (const l of node.listeners.slice()) if (l.type === type && !l.capture) l.fn();
  }
}

/** xterm 5.5 as it behaves: `open()` adds keydown (capture) on its textarea; a special key
 * (arrows, Enter, Esc, Tab, Backspace) is turned into bytes and handed to onData synchronously. */
function xterm(parent: Node, onData: (data: string) => void) {
  const textarea = new Node(parent);
  let key = "";
  textarea.addEventListener("keydown", () => onData(key), true);
  return {
    textarea,
    press(bytes: string) {
      key = bytes;
      textarea.dispatch("keydown");
    },
  };
}

const keys = ["\x1b[B", "\x1b[A", "\r", "\x1b", "\t", "\x7f", "\x1bOB"];

afterEach(() => vi.useRealTimers());

test("F66: the old mark on the textarea comes after xterm's own keydown, so an arrow after a pause is thrown away", () => {
  vi.useFakeTimers();
  const parent = new Node();
  const gate = personGate();
  const sent: string[] = [];
  const term = xterm(parent, (data) => gate.accept() && sent.push(data));
  // As before the fix: our listener on the same textarea, added after term.open().
  term.textarea.addEventListener("keydown", gate.mark, true);
  vi.advanceTimersByTime(100);
  term.press("\x1b[B");
  expect(sent).toEqual([]);
});

test("F66: watching the console's container in capture marks the person before xterm emits the key: arrows, Enter, Esc, Tab, Backspace go", () => {
  vi.useFakeTimers();
  const parent = new Node();
  const gate = personGate();
  const sent: string[] = [];
  const term = xterm(parent, (data) => gate.accept() && sent.push(data));
  // Added after term.open(), as late as possible: the ancestor's capture still runs first.
  watchPerson(parent, gate.mark);
  for (const key of keys) {
    vi.advanceTimersByTime(100);
    term.press(key);
  }
  expect(sent).toEqual(keys);
});

test("F66: the emulator's own answers to the CLI's queries, with no key before them, still never go", () => {
  vi.useFakeTimers();
  const parent = new Node();
  const gate = personGate();
  const sent: string[] = [];
  const emit = (data: string) => gate.accept() && sent.push(data);
  xterm(parent, emit);
  watchPerson(parent, gate.mark);
  vi.advanceTimersByTime(100);
  for (const answer of ["\x1b[?1;2c", "\x1b[12;5R", "\x1b]11;rgb:0808/1414/2020\x1b\\"]) emit(answer);
  expect(sent).toEqual([]);
  // A mark lasts a moment only: a query answered 40 ms after the key is not typing.
  parent.dispatch("keydown");
  vi.advanceTimersByTime(40);
  emit("\x1b[?1;2c");
  expect(sent).toEqual([]);
});

test("F66: stopping the watch removes every listener it added; watching again does not double them", () => {
  const parent = new Node();
  const gate = personGate();
  const stop = watchPerson(parent, gate.mark);
  expect(parent.listeners.map((l) => [l.type, l.capture])).toEqual(personEvents.map((type) => [type, true]));
  stop();
  expect(parent.listeners).toEqual([]);
  const again = watchPerson(parent, gate.mark);
  expect(parent.listeners.length).toBe(personEvents.length);
  again();
  expect(parent.listeners).toEqual([]);
  gate.dispose();
  expect(gate.accept()).toBe(false);
});
