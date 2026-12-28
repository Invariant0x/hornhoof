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

/** The commands `rest` begins with, one bare or a fence of them, and the length taken: an object without an `action`
    is taken whole and commands nothing. The inbox's `block`. */
function block(rest: string): { commands: string[]; length: number } | undefined {
  const first = (from: number) => {
    const found = rest[from] === "{" ? balancedObjects(rest.slice(from)).next().value : undefined;
    if (!found) return;
    try {
      const command = typeof JSON.parse(found.text).action === "string";
      return { text: found.text, command, end: from + found.end };
    } catch {
      return;
    }
  };
  const past = (pattern: RegExp, from: number) => {
    pattern.lastIndex = from;
    return pattern.test(rest) ? pattern.lastIndex : undefined;
  };
  const start = past(/[ \t]*/y, 0)!;
  let at = past(/```[^\n]*\n\s*/y, start);
  if (at === undefined) {
    const one = first(start);
    return one && { commands: one.command ? [one.text] : [], length: one.end };
  }
  const commands: string[] = [];
  for (;;) {
    const closed = past(/```(?=\s|$)/y, at);
    if (closed !== undefined) return commands.length ? { commands, length: closed } : undefined;
    const one = first(at);
    if (!one?.command) return;
    commands.push(one.text);
    at = past(/\s*/y, one.end)!;
  }
}

/** An answer as its words and its command, read as the inbox's `commands_of` reads it: a JSON object with an
    `action`, bare or fenced, that begins a line is a command, wherever it stands; the rest is words, all of them. Of
    several commands the last is the page's. `undefined`: it has none. */
export function commandOf(raw: string): { words: string; command: string } | undefined {
  const answer = raw.replace(/\r\n?/g, "\n");
  const words: string[] = [];
  let command: string | undefined;
  let said = 0;
  for (let at = 0; at < answer.length; ) {
    const found = block(answer.slice(at));
    let end = at + (found?.length ?? 0);
    if (found?.commands.length) {
      words.push(answer.slice(said, at));
      command = found.commands.at(-1);
      said = at = end;
      continue;
    }
    const line = answer.indexOf("\n", end);
    at = line < 0 ? answer.length : line + 1;
  }
  if (command === undefined) return;
  words.push(answer.slice(said));
  return { words: words.map((w) => w.trim()).filter(Boolean).join("\n\n"), command };
}

/** One `{…}` found in a text: where it starts, where it ends (exclusive) and its text. */
export type ObjectSpan = { start: number; end: number; text: string };

/**
 * The balanced top-level `{…}` of a text, in order: braces inside JSON strings (with their escapes) do not count.
 * Scanning stops at the first object that never closes. Only where the objects are; whether one is wanted, and what
 * may stand around it, is the caller's rule.
 */
export function* balancedObjects(text: string): Generator<ObjectSpan> {
  let start = text.indexOf("{");
  while (start !== -1) {
    const end = closingOf(text, start);
    if (end === undefined) return;
    yield { start, end, text: text.slice(start, end) };
    start = text.indexOf("{", end);
  }
}

/** The index after the brace that closes the one at `start`, if it closes. */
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
