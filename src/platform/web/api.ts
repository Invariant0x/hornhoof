import { useCallback, useEffect, useRef, useState } from "react";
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

/** Keep only the server's public error code. Older transports wrap it in a body. */
export function apiCode(error: unknown): string | undefined {
  if (error instanceof ApiError && error.code) return error.code;
  if (isRecord(error) && isRecord(error.body) && typeof error.body.code === "string") return error.body.code;
  return undefined;
}

/** The text of an error in the interface language: the dictionary's text for its code, else its own text, else `fallback`. */
export function errorText(error: unknown, words: Readonly<Record<string, string>>, fallback: string): string {
  const code = apiCode(error);
  if (code && Object.hasOwn(words, code)) return words[code]!;
  return error instanceof Error && error.message ? error.message : fallback;
}

/** What is said when the server gives no words of its own: many screens print an error's message as it is,
 * so it has to be in the language of the interface, which `LocaleProvider` writes on the page. */
function unsaid(key: "refused" | "silent" | "foreign" | "address"): string {
  const words = {
    en: { refused: "The request was refused. Check your access.", silent: "No answer from the app.", foreign: "The request was refused.", address: "Unknown request address" },
    ru: { refused: "Запрос отклонён. Проверьте доступ.", silent: "Нет ответа от приложения.", foreign: "Запрос отклонён.", address: "Неизвестный адрес запроса" },
    "pt-BR": { refused: "O pedido foi recusado. Verifique o acesso.", silent: "O aplicativo não respondeu.", foreign: "O pedido foi recusado.", address: "Endereço de pedido desconhecido" },
  };
  const language = typeof document === "undefined" ? "" : document.documentElement.lang;
  return words[language === "ru" || language === "pt-BR" ? language : "en"][key];
}

/** The refusals people meet, for those who read no Russian: by the server's code, else by the status. */
const met: Readonly<Record<"en" | "pt-BR", Readonly<Record<string, string>>>> = {
  en: {
    "401": "Sign in to the project.",
    "403": "Access denied.",
    paused: "Work is paused.",
    busy: "Another operation is running. Try again shortly.",
    limit: "The limit is reached.",
    subscription_cap: "The subscription threshold set for the project is reached.",
    profile_changed: "The active profile has changed.",
    outcome_unknown: "It is not known whether the previous request went through.",
    not_connected: "Not connected.",
    "machine-offline": "That computer is offline.",
    unavailable: "Not available right now. Try again.",
    upstream_rejected: "The model provider refused the request.",
  },
  "pt-BR": {
    "401": "Entre no projeto.",
    "403": "Acesso negado.",
    paused: "O trabalho está em pausa.",
    busy: "Outra operação está em andamento. Tente novamente em instantes.",
    limit: "O limite foi atingido.",
    subscription_cap: "O limite de uso da assinatura definido para o projeto foi atingido.",
    profile_changed: "O perfil ativo mudou.",
    outcome_unknown: "Não se sabe se o pedido anterior foi concluído.",
    not_connected: "Não conectado.",
    "machine-offline": "Esse computador está desconectado.",
    unavailable: "Indisponível no momento. Tente novamente.",
    upstream_rejected: "O provedor do modelo recusou o pedido.",
  },
};

/** The server's text of a refusal as the page shows it: a Russian one never reaches an English or Portuguese page. */
function readable(text: string, status: number, code?: string): string {
  const language = typeof document === "undefined" ? "" : document.documentElement?.lang;
  if ((language !== "en" && language !== "pt-BR") || !/[А-Яа-яЁё]/.test(text)) return text;
  const words = met[language];
  return words[code ?? ""] ?? words[status] ?? `${unsaid("foreign")}${code ? ` (${code})` : ""}`;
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
  });
  if (res.status === 204) return undefined as T;
  const value = await res.json().catch(() => null);
  if (!res.ok) {
    const code = typeof value?.code === "string" ? value.code : undefined;
    throw new ApiError(
      res.status,
      typeof value?.error === "string" ? readable(value.error, res.status, code) : unsaid("refused"),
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

function isDocumentWrite(path: string, method: string): boolean {
  const cleanPath = path.split(/[?#]/, 1)[0] ?? path;
  return (
    (method === "POST" && cleanPath === "/api/project") ||
    (method === "PUT" &&
      cleanPath.startsWith("/api/") &&
      cleanPath.endsWith("/state") &&
      cleanPath.length > "/api//state".length)
  );
}

let fallbackKeySeq = 0;
function newIdempotencyKey(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  if (uuid) return `cmd-${uuid}`;
  const getRandomValues = globalThis.crypto?.getRandomValues?.bind(globalThis.crypto);
  if (getRandomValues) {
    const bytes = new Uint8Array(16);
    getRandomValues(bytes);
    const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
    return `cmd-${hex}`;
  }
  fallbackKeySeq = (fallbackKeySeq + 1) % 1_000_000;
  const stamp = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 10) || "0";
  return `cmd-${stamp}-${fallbackKeySeq}-${rand}`.slice(0, 64).replace(/[^A-Za-z0-9]+$/, "0");
}

// Only a real 507 on a known state write is retried, with the identical
// string body (carrying its revision) and Idempotency-Key. Everything else fails at once.
export async function apiWrite<T>(path: string, init: RequestInit): Promise<T> {
  const method = (init.method ?? "GET").toUpperCase();
  let requestInit = init;
  if (isDocumentWrite(path, method)) {
    const headers = new Headers(init.headers);
    if (!headers.has("Idempotency-Key")) {
      headers.set("Idempotency-Key", newIdempotencyKey());
    }
    requestInit = { ...init, headers };
  }
  const retry =
    typeof init.body === "string" && (method === "POST" || method === "PUT") && !!storageWrites?.test(path);
  let delay = 1000;
  for (;;) {
    try {
      return await api<T>(path, requestInit);
    } catch (error) {
      if (!retry || !(error instanceof ApiError) || error.status !== 507) throw error;
    }
    await pause(delay, init.signal ?? undefined);
    delay = Math.min(delay * 2, 30000);
  }
}

/** What a view does around one of its actions; the texts and what is shown stay with the view. */
export type ActionHooks = {
  /** The action begins: show it busy and clear the last failure. */
  started(): void;
  /** The action failed while the view still shows it. */
  failed(error: unknown): void;
  /** The latest action is over (not called for one a newer action replaced, nor after `close`). */
  ended(): void;
  /** Reads the state again after a failure, under the failed action's signal. */
  reload(signal: AbortSignal): Promise<void>;
};

/**
 * The calls of one view: reading its state and its actions, one action at a time. A new action cancels the one
 * before it; a failed action shows its error and reads the state again; once the view is closed, nothing that was
 * under way reports back. No framework: a view opens it when it appears and closes it when it goes.
 */
export class ViewCalls {
  #live = false;
  #action: AbortController | null = null;

  /** Whether the view is shown (between `open` and its close). */
  get live(): boolean {
    return this.#live;
  }

  /** The view appears and reads its state; the function returned closes it (an effect's cleanup). */
  open(read: (signal: AbortSignal) => Promise<void>): () => void {
    this.#live = true;
    const ctrl = new AbortController();
    void read(ctrl.signal);
    return () => {
      this.#live = false;
      ctrl.abort();
      this.#action?.abort();
      this.#action = null;
    };
  }

  /** Reads into the view: a read that was cancelled, or that outlived the view, shows nothing. */
  async read<T>(
    signal: AbortSignal | undefined,
    fetch: (signal?: AbortSignal) => Promise<T>,
    show: (state: T) => void,
    fail: (error: unknown) => void,
  ): Promise<void> {
    let state: T;
    try {
      state = await fetch(signal);
    } catch (error) {
      if (this.#live && !signal?.aborted) fail(error);
      return;
    }
    if (this.#live && !signal?.aborted) show(state);
  }

  /** Runs an action under its own signal, cancelling the one before it. */
  async run(action: (signal: AbortSignal) => Promise<void>, hooks: ActionHooks): Promise<void> {
    this.#action?.abort();
    const ctrl = new AbortController();
    this.#action = ctrl;
    hooks.started();
    try {
      await action(ctrl.signal);
    } catch (error) {
      if (!this.#live || ctrl.signal.aborted) return;
      hooks.failed(error);
      await hooks.reload(ctrl.signal);
    } finally {
      if (this.#live && this.#action === ctrl) {
        this.#action = null;
        hooks.ended();
      }
    }
  }
}

/** An answer as the words and the command it ends with, as the inbox's `command_of` splits it: a JSON object with
    an `action`, bare or fenced, that begins a line and ends the answer. `undefined`: it ends with none. */
export function commandOf(raw: string): { words: string; command: string } | undefined {
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  for (const { index } of answer.matchAll(/^/gm)) {
    const tail = answer.slice(index).trim();
    const command = /^```(?:json)?\n([\s\S]*?)\n?```$/i.exec(tail)?.[1]?.trim() ?? tail;
    if (!command.startsWith("{")) continue;
    try {
      if (typeof JSON.parse(command).action === "string") return { words: answer.slice(0, index).trim(), command };
    } catch {
      /* Not a command from here on. */
    }
  }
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

/** A JSON object: not `null`, not an array. */
export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The entries of a list in an answer that `item` can read; anything but a list is a bad answer. */
export function listOf<T>(value: unknown, item: (entry: Record<string, unknown>) => T | null): T[] {
  if (!Array.isArray(value)) throw new Error("bad_response");
  return value.flatMap((entry) => {
    const out = isRecord(entry) ? item(entry) : null;
    return out === null ? [] : [out];
  });
}

/** A text without control characters (a tab and a line's end stay) and without blank edges. */
export const cleanText = (text: string) =>
  text
    .replace(/\r\n?/g, "\n")
    .replace(/(?![\t\n])\p{Cc}/gu, "")
    .trim();

/** What a text field may be: empty only when the slice says so. */
export type TextRule = { empty?: boolean };
/** What a number field may be: always finite; not below `min` when the slice gives one. */
export type NumberRule = { min?: number };

const absent = (value: unknown) => value === undefined || value === null;

/**
 * Readers of the fields of an answer a client got: each returns the value with its type or throws a technical
 * `Invalid field|number|enum: <name>`. The rule of each field (may it be empty, negative, which values) is the slice's.
 */
export const fields = {
  text(value: unknown, name: string, rule: TextRule = {}): string {
    if (typeof value !== "string" || (!rule.empty && !value)) throw new Error(`Invalid field: ${name}`);
    return value;
  },
  optionalText(value: unknown, name: string, rule: TextRule = {}): string | undefined {
    return absent(value) ? undefined : fields.text(value, name, rule);
  },
  number(value: unknown, name: string, rule: NumberRule = {}): number {
    if (typeof value !== "number" || !Number.isFinite(value) || (rule.min !== undefined && value < rule.min)) {
      throw new Error(`Invalid number: ${name}`);
    }
    return value;
  },
  optionalNumber(value: unknown, name: string, rule: NumberRule = {}): number | undefined {
    return absent(value) ? undefined : fields.number(value, name, rule);
  },
  oneOf<T extends string>(value: unknown, allowed: ReadonlySet<T>, name: string): T {
    for (const option of allowed) if (option === value) return option;
    throw new Error(`Invalid enum: ${name}`);
  },
  optionalOneOf<T extends string>(value: unknown, allowed: ReadonlySet<T>, name: string): T | undefined {
    return absent(value) ? undefined : fields.oneOf(value, allowed, name);
  },
};

/** The address of a read for one member: `?memberId=` when a member is named, the address itself otherwise. */
export function buildUrl(endpoint: string, memberId?: string): string {
  if (!memberId) return endpoint;
  return `${endpoint}?memberId=${encodeURIComponent(memberId)}`;
}

/** The machine code of a failure for the words of the current language; a sentence is never taken for a code. */
export function errorCode(error: unknown): string {
  const code = apiCode(error) ?? (error instanceof Error ? error.message : "");
  return /^[a-z][a-z0-9_]{0,63}$/.test(code) ? code : "failed";
}

export type ActionSinks = {
  busy: (on: boolean) => void;
  error: (code: string | null) => void;
  reload: () => void;
};

/** One action of a panel: busy while it runs, its failure as a code, a reload after it succeeded. */
export async function runAction<A, T>(api: A, action: (api: A) => Promise<T>, sinks: ActionSinks): Promise<T | null> {
  sinks.busy(true);
  try {
    const out = await action(api);
    sinks.error(null);
    sinks.reload();
    return out;
  } catch (e) {
    sinks.error(errorCode(e));
    return null;
  } finally {
    sinks.busy(false);
  }
}

/**
 * What a panel of a service needs: the loaded data, the code of the last failure, whether an action runs, and
 * `run` for the actions. `key` (an address, say) loads again when it changes.
 */
export function useResource<O, A>(api: A, load: (api: A, signal?: AbortSignal) => Promise<O>, key = "") {
  const [record, update] = useState<{ key: string; data: O | null; error: string | null }>();
  const [busy, setBusy] = useState(false);
  const [calls] = useState(() => new ViewCalls());
  const [revision, reload] = useState(0);
  const latest = useRef({ api, load });
  latest.current = { api, load };
  const action = useRef<AbortController | null>(null);

  useEffect(() => {
    setBusy(false);
    const close = calls.open((signal) => calls.read(
      signal,
      () => latest.current.load(latest.current.api, signal),
      (data) => update({ key, data, error: null }),
      (error) => update({ key, data: null, error: errorCode(error) }),
    ));
    return () => {
      close();
      action.current?.abort();
      action.current = null;
    };
  }, [calls, key, revision]);

  const run = useCallback(async <T>(send: (api: A) => Promise<T>) => {
    if (!calls.live || action.current) return null;
    const pending = new AbortController();
    action.current = pending;
    const result = await runAction(latest.current.api, send, {
      busy: (on) => { if (!pending.signal.aborted) setBusy(on); },
      error: (code) => {
        if (!pending.signal.aborted) update((prior) => ({ key, data: prior?.key === key ? prior.data : null, error: code }));
      },
      reload: () => { if (!pending.signal.aborted) reload((n) => n + 1); },
    });
    if (pending.signal.aborted) return null;
    action.current = null;
    return result;
  }, [calls, key]);
  const state = record?.key === key ? record : undefined;
  return { data: state?.data ?? null, error: state?.error ?? null, busy, run };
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
