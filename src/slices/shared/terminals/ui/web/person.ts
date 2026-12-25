/** What a person does to the console: keys, paste and composition, and the clicks, wheel and drags a CLI asked to hear. */
export const personEvents = [
  "keydown",
  "keypress",
  "beforeinput",
  "input",
  "paste",
  "compositionend",
  "mousedown",
  "mouseup",
  "mousemove",
  "wheel",
  "touchstart",
  "touchend",
] as const;

type Root = Pick<EventTarget, "addEventListener" | "removeEventListener">;

/** "A person just acted", for a moment. The emulator's own answers to the CLI's queries
 * (cursor position, device attributes, colours) come with no such mark and never go back. */
export function personGate(ms = 40) {
  let marked = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    mark() {
      marked = true;
      clearTimeout(timer);
      timer = setTimeout(() => (marked = false), ms);
    },
    accept: () => marked,
    dispose() {
      clearTimeout(timer);
      marked = false;
    },
  };
}

/** Listens on the console's container in the capture phase. An ancestor's capture listener runs
 * before any listener on xterm's textarea, whatever the order they were added in: xterm 5.5 handles
 * keydown there and hands arrows, Enter, Esc, Tab and Backspace to onData at once. */
export function watchPerson(root: Root, mark: (event?: Event) => void): () => void {
  for (const name of personEvents) root.addEventListener(name, mark, true);
  return () => {
    for (const name of personEvents) root.removeEventListener(name, mark, true);
  };
}

/** Several lines or a control character: the server must know this is a paste, or a CLI takes each line as sent.
 * The one place that decides it, on the whole clipboard text. */
export const needsPasteMark = (text: string) => /[\p{Cc}\u2028\u2029]/u.test(text);

/** Takes such a paste before the emulator sees it (it would add boundaries of its own or turn lines into bare
 * `\r`) and hands the text over. One line is left to the emulator, as typing. */
export function watchPaste(root: Root, send: (text: string) => void): () => void {
  const listener = (event: Event) => {
    const text = (event as ClipboardEvent).clipboardData?.getData("text/plain") ?? "";
    if (!needsPasteMark(text)) return;
    event.preventDefault();
    event.stopPropagation();
    // The server turns `\r\n` into `\n` request by request: a pair cut at the boundary would give two lines.
    send(text.replaceAll("\r\n", "\n"));
  };
  root.addEventListener("paste", listener, true);
  return () => root.removeEventListener("paste", listener, true);
}
