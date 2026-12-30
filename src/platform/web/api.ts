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

  /** Takes what the server has now with nothing pressed: for what changes by itself. A read that fails says nothing. */
  const reread = (signal: AbortSignal) =>
    load(signal).then((next) => void (signal.aborted || setData(next)), () => undefined);
  return { data, error, busy, run, reread };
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

export { PRINT, installerLine, releaseInstaller, validOrigin } from "./installer";
