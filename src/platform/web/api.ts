import { useEffect, useRef, useState } from "react";
import { say } from "./said";
/** For what was stored and for a slice's own requests: `api` already says its refusals. */
export { say };
/**
 * A refused request. `message` is the server's text (kept as the fallback); `code` is the server's optional stable
 * machine id of the refusal (NEED §29), which a client translates with its own dictionary.
 */
export class ApiError extends Error {
  /** Optional names for the caller's UI. Keep paths out of serialized error reports. */
  declare readonly files?: readonly string[];
  /** Optional subcode for a more specific explanation in the calling screen. */
  declare readonly reason?: string;

  constructor(
    public status: number,
    message: string,
    public code?: string,
    files?: unknown,
    reason?: unknown,
  ) {
    super(message);
    this.name = "ApiError";
    if (typeof reason === "string" && /^[a-z0-9_]{1,64}$/.test(reason)) {
      Object.defineProperty(this, "reason", { value: reason });
    }
    if (Array.isArray(files) && files.length && files.every((file) => typeof file === "string" && file.length)) {
      Object.defineProperty(this, "files", { value: files });
    }
  }
}

/**
 * Marks a part of a letter that stays the same from one letter to the next: the server gives it to the client in
 * its system place (`app_core::standing`, the same two characters).
 */
export const standing = (text: string) => (text ? `\uE000${text}\uE001` : "");

/** The server's public code of a refusal. */
export const apiCode = (error: unknown) => (error instanceof ApiError ? error.code : undefined);

/** The text of an error in the interface language: the dictionary's text for its code, else its own text, else `fallback`. */
export function errorText(error: unknown, words: Readonly<Record<string, string>>, fallback: string): string {
  const code = apiCode(error);
  if (code && Object.hasOwn(words, code)) return words[code]!;
  return error instanceof Error && error.message ? error.message : fallback;
}

/** What is said when the server gives no words of its own: many screens print an error's message as it is,
 * so it has to be in the language of the interface, which `LocaleProvider` writes on the page. */
function unsaid(key: "refused" | "silent" | "address"): string {
  const words = {
    en: { refused: "The request was refused. Check your access.", silent: "No answer from the app.", address: "Unknown request address" },
    ru: { refused: "Запрос отклонён. Проверьте доступ.", silent: "Нет ответа от приложения.", address: "Неизвестный адрес запроса" },
    "pt-BR": { refused: "O pedido foi recusado. Verifique o acesso.", silent: "O aplicativo não respondeu.", address: "Endereço de pedido desconhecido" },
  };
  const language = typeof document === "undefined" ? "" : document.documentElement.lang;
  return words[language === "ru" || language === "pt-BR" ? language : "en"][key];
}

/** The server speaks English; the page says it in the person's language. */
export function told(text: string): string {
  const language = typeof document === "undefined" ? "" : document.documentElement?.lang;
  return language === "ru" || language === "pt-BR" ? say(text, language) : text;
}

export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (!path.startsWith("/api/")) throw new Error(unsaid("address"));
  const headers = new Headers(init.headers);
  headers.set("Accept", "application/json");
  headers.set("X-Hornhoof", "bridge");
  if (init.body) headers.set("Content-Type", "application/json");
  const res = await fetch(path, {
    ...init,
    cache: "no-store",
    redirect: "error",
    mode: "same-origin",
    credentials: "same-origin",
    headers,
  }).catch((error: unknown) => {
    // The browser's own words for a line that is down are not in the person's language. An abort passes as it is.
    throw error instanceof TypeError ? new TypeError(unsaid("silent"), { cause: error }) : error;
  });
  if (res.status === 204) return undefined as T;
  const value = await res.json().catch(() => null);
  // A proxy in front of a server that is away answers with a page of its own: the line is down, as when nothing answers.
  const gateway = (res.status >= 502 && res.status <= 504) || (res.status >= 520 && res.status <= 530);
  if (gateway && typeof value?.error !== "string") throw new TypeError(unsaid("silent"));
  if (!res.ok) {
    const code = typeof value?.code === "string" ? value.code : undefined;
    throw new ApiError(
      res.status,
      typeof value?.error === "string" ? told(value.error) : unsaid("refused"),
      code,
      value?.files,
      value?.reason,
    );
  }
  if (!value) throw new ApiError(res.status, unsaid("silent"));
  return value as T;
}

/** A request's signal bounded in time: it aborts when `signal` does (if given) or after `ms`. The term is the slice's. */
export function bounded(signal: AbortSignal | undefined, ms: number): AbortSignal {
  return signal ? AbortSignal.any([signal, AbortSignal.timeout(ms)]) : AbortSignal.timeout(ms);
}

/** A state update for a late answer: it changes the panel or form only while that is still the one that asked. */
export function ifStill<T>(asked: T, next: T): (now: T) => T {
  return (now) => (now === asked ? next : now);
}

/** The addresses whose state writes wait out a full disk (507) and retry; the host's composition table names them. */
let storageWrites: RegExp | undefined;
export function allowStorageWrites(routes: RegExp) {
  storageWrites = routes;
}
function pause(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const abort = () => {
      clearTimeout(timer);
      reject(signal?.reason ?? new DOMException("Aborted", "AbortError"));
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", abort);
      resolve();
    }, ms);
    if (signal?.aborted) return abort();
    signal?.addEventListener("abort", abort, { once: true });
  });
}

/** A new random id. A page opened over plain http has no `randomUUID`. */
export function randomId(): string {
  return (
    crypto.randomUUID?.() ??
    Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("")
  );
}

// Only a real 507 on a known state write is retried, with the identical
// string body (carrying its revision). Everything else fails at once.
export async function apiWrite<T>(path: string, init: RequestInit): Promise<T> {
  const method = (init.method ?? "GET").toUpperCase();
  const retry =
    typeof init.body === "string" && (method === "POST" || method === "PUT") && !!storageWrites?.test(path);
  let delay = 1000;
  for (;;) {
    try {
      return await api<T>(path, init);
    } catch (error) {
      if (!retry || !(error instanceof ApiError) || error.status !== 507) throw error;
    }
    await pause(delay, init.signal ?? undefined);
    delay = Math.min(delay * 2, 30000);
  }
}

/** Where the backticks at `start` stop holding no command: after inline code of a line; of a fence, after the
    backticks alone. */
function pastWords(answer: string, start: number): number {
  const run = /`*/y;
  run.lastIndex = start;
  const ticks = run.exec(answer)![0];
  const line = answer.slice(start + ticks.length).split("\n", 1)[0]!;
  if (ticks.length < 3 || /[`{]/.test(line)) {
    const closing = line.indexOf(ticks);
    return start + ticks.length + (closing < 0 ? 0 : closing + ticks.length);
  }
  return start + ticks.length;
}

/** An object in backticks with no words beside it, as the server's `alone` finds it: its place takes the
    backticks with it. */
function alone(answer: string, start: number) {
  const open = /(`+) *\{/y;
  open.lastIndex = start;
  const ticks = open.exec(answer)?.[1];
  if (!ticks) return;
  const from = open.lastIndex - 1;
  const close = closingOf(answer, from);
  if (close === undefined) return;
  const after = answer.slice(close).trimStart();
  if (!after.startsWith(ticks)) return;
  const before = answer.slice(answer.lastIndexOf("\n", start) + 1, start);
  if (/\p{L}/u.test(before + after.slice(ticks.length).split("\n", 1)[0]!)) return;
  const text = answer.slice(from, close);
  try {
    const value = JSON.parse(text) as Record<string, unknown>;
    return { start, end: answer.length - after.length + ticks.length, text, value };
  } catch {
    return;
  }
}

/** The objects of an answer that stand outside its words, as the server's `blocks::cut` finds them: inline code of
    a line of words is words. An object that does not read comes with no `value`. */
export function answerObjects(answer: string) {
  const objects: { start: number; end: number; text: string; value?: Record<string, unknown> }[] = [];
  const next = /[{`]/g;
  for (let at = 0; ; ) {
    next.lastIndex = at;
    const start = next.exec(answer)?.index;
    if (start === undefined) return objects;
    if (answer[start] === "`") {
      const code = alone(answer, start);
      if (code) objects.push(code);
      at = code?.end ?? pastWords(answer, start);
      continue;
    }
    const end = closingOf(answer, start) ?? answer.length;
    const text = answer.slice(start, end);
    try {
      objects.push({ start, end, text, value: JSON.parse(text) });
      at = end;
    } catch {
      objects.push({ start, end, text });
      at = start + 1;
    }
  }
}

/** An answer as its words and its command: an object with an `action`, wherever it stands outside the words. A
    fence that held nothing else goes with it. Of several commands the last is the page's. `undefined`: it has none.
    With `mine` only the commands it picks are taken out, and the others stay among the words. */
export function commandOf(
  raw: string,
  mine = (value: Record<string, unknown>) => typeof value.action === "string",
): { words: string; command: string } | undefined {
  const answer = raw.replace(/\r\n?/g, "\n");
  let command: string | undefined;
  const places: { start: number; end: number }[] = [];
  for (const { start, end, text, value } of answerObjects(answer)) {
    if (!value || !mine(value)) continue;
    command = text;
    const last = places.at(-1);
    if (last && !answer.slice(last.end, start).trim()) last.end = end;
    else places.push({ start, end });
  }
  if (command === undefined) return;
  const words: string[] = [];
  let from = 0;
  for (const place of places) {
    let before = answer.slice(from, place.start);
    const after = answer.slice(place.end).trimStart();
    from = place.end;
    const open = /```+[^\s`]*\s*$/.exec(before);
    const inside = answer.slice(0, place.start).split("```").length % 2 === 0;
    if (open && inside && (!after || after.startsWith("```"))) {
      before = before.slice(0, open.index);
      from = answer.length - after.replace(/^`+/, "").length;
    }
    words.push(before);
  }
  words.push(answer.slice(from));
  return { words: words.map((w) => w.trim()).filter(Boolean).join("\n\n"), command };
}

/** The index after the brace that closes the one at `start`, if it closes: braces in JSON strings do not count. */
function closingOf(text: string, start: number): number | undefined {
  let depth = 0;
  let inString = false;
  let escaped = false;
  for (let i = start; i < text.length; i++) {
    const ch = text[i];
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') inString = true;
    else if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) return i + 1;
    }
  }
  return undefined;
}

/** A text without control characters (a tab and a line's end stay) and without blank edges. */
export const cleanText = (text: string) =>
  text
    .replace(/\r\n?/g, "\n")
    .replace(/(?![\t\n])\p{Cc}/gu, "")
    .trim();

/** The machine code of a failure for the words of the current language; a sentence is never taken for a code. */
export function errorCode(error: unknown): string {
  const code = apiCode(error) ?? (error instanceof Error ? error.message : "");
  return /^[a-z][a-z0-9_]{0,63}$/.test(code) ? code : "failed";
}

/**
 * What a panel needs of its service: the data, the last failure, whether an action runs, and `run` for its actions.
 * After an action, done or refused, the data is read again, and so it is when `key` changes; a read that fails leaves
 * what is shown. Nothing under way reports back once the panel is gone.
 */
export function useResource<O>(load: (signal: AbortSignal) => Promise<O>, key?: unknown) {
  const [data, setData] = useState<O | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  /** Of the panel as it is shown now; set before anything in it can be pressed. */
  const life = useRef<AbortSignal>(null!);

  async function read(signal: AbortSignal) {
    try {
      const next = await load(signal);
      if (!signal.aborted) setData(next);
    } catch (failure) {
      if (!signal.aborted) setError(failure);
    }
  }

  useEffect(() => {
    const shown = new AbortController();
    life.current = shown.signal;
    setBusy(false);
    setError(null);
    void read(shown.signal);
    return () => shown.abort();
  }, [key]);

  /** Gives the answer of the action, or `null` when it was refused. */
  async function run<T>(action: (signal: AbortSignal) => Promise<T>): Promise<T | null> {
    const signal = life.current;
    setBusy(true);
    setError(null);
    let answer: T | null = null;
    try {
      answer = await action(signal);
    } catch (failure) {
      if (!signal.aborted) setError(failure);
    }
    await read(signal);
    if (!signal.aborted) setBusy(false);
    return answer;
  }

  return { data, error, busy, run };
}

/** How long one polled read may take: a computer that slept or changed its network can leave one hanging forever. */
export const READ_LIMIT_MS = 30_000;

/** Reads now and every `interval` while the page is seen: a hidden page asks nothing and drops the read under way,
 * returning to it asks at once. One read at a time; one older than `READ_LIMIT_MS` has failed: it is aborted as timed
 * out (see `left`) and the next tick reads again. Returns the way to stop. */
export function pollVisible(interval: number, read: (signal: AbortSignal) => unknown) {
  let active: AbortController | undefined;
  let since = 0;
  function stop() {
    active?.abort();
    active = undefined;
  }
  async function update() {
    if (globalThis.document?.hidden) return stop();
    if (active) {
      if (Date.now() - since < READ_LIMIT_MS) return;
      active.abort(new DOMException("The read ran out of time", "TimeoutError"));
      active = undefined;
      return;
    }
    const request = new AbortController();
    active = request;
    since = Date.now();
    try {
      await read(request.signal);
    } finally {
      if (active === request) active = undefined;
    }
  }
  void update();
  const timer = setInterval(() => void update(), interval);
  globalThis.document?.addEventListener("visibilitychange", update);
  return () => {
    stop();
    clearInterval(timer);
    globalThis.document?.removeEventListener("visibilitychange", update);
  };
}

/** Whether a polled read was given up by leaving it. One that ran out of its time was not: it has failed. */
export const left = (signal?: AbortSignal) => !!signal?.aborted && signal.reason?.name !== "TimeoutError";

/** A state update for a polled answer: one that says the same keeps the old object, and nothing is drawn again. */
export function keepSame<T>(next: T): (now: T) => T {
  return (now) => (JSON.stringify(now) === JSON.stringify(next) ? now : next);
}

export { PRINT, installerLine, validOrigin } from "./installer";
