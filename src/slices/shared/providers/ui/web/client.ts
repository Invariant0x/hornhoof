import { api, ApiError } from "#api";
import chatRequest from "../../contract/chat-request.json";
import { language, wording, type Wording } from "./wording";
import { parseHandIn } from "./handInShape";
import type { HandIn, Member, ReplySchema } from "@contract";
type Preferences = Pick<Member, "model" | "effort">;

export const endpoint = "/api/shared/providers";
export const maxMessage = 24_000;
const maxPayload = 65_536;
/** The id of a letter is at most this long (shared with the lender that checks it). */
const requestIdMax = chatRequest.requestIdMax;
const controlled = (text: string) => [...text].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127);
const machinePath = /^\/api\/shared\/machines\/[0-9a-f]{64}\/providers$/;
export function isProviderEndpoint(value: unknown): value is string {
  return typeof value === "string" && (value === endpoint || machinePath.test(value));
}
/** `codex_api`: Codex API, a profile of its own for Codex's task lines only (no chat, no terminal). */
export type Kind = "plan" | "api" | "claude" | "kimi" | "antigravity" | "custom_api" | "glm" | "local_model" | "codex_api";
export type Profile = {
  id: string;
  name: string;
  kind: Kind;
  calls: number;
  limit: number;
  week: number;
};
export type Catalog = {
  active: string;
  profiles: Profile[];
  /** Only delegated catalogs advertise permissions. Local access is checked on the host. */
  allowNew?: boolean;
};
export function matchesKind(kind: Kind, actual: Kind): boolean {
  return kind === actual || (kind === "custom_api" && actual === "api");
}
export function canCreateProfile(base: string, catalog: Catalog | undefined): boolean {
  if (!catalog || !isProviderEndpoint(base)) return false;
  if (base === endpoint) return true;
  return catalog.allowNew === true;
}
export type Waiting = { status: "waiting"; url: string; code: string };
export type Ticket = { expectedProfile: string; attempt: string };
export type ClaudePage = { status: "waiting"; method: "claude"|"antigravity"; url: string; submitted: boolean };
export type Login = Waiting | { status: "connected" | "offline" | "failed" };
export type Auth = Login | ClaudePage;

/** The server's 409 while the CLI's own screen waits for its owner (contract 2/3b): passed on as it is. */
export const OWNER_ACTION_REQUIRED = "owner_action_required";

/** The text of the server's 503 `paused` answer. */
export const PAUSED = "Работа на паузе";

/** The server's reason of a turn its profile is not made for (409): Codex API without a task. */
export const PROFILE_NOT_SUPPORTED = "profile_not_supported";

/** The words of 409 profile_not_supported by the refused profile's kind, never by the server's text. */
function notSupported(kind: Kind | undefined, words: Wording = wording()) {
  return kind === "codex_api" ? words.notSupportedCodexApi : words.notSupported;
}

/** The kind of a profile as the catalog names it (a read of the local catalog, no provider is asked); unknown on any failure. */
async function kindOf(base: string, id: string, signal?: AbortSignal): Promise<Kind | undefined> {
  try {
    const catalog = await api<Catalog>(base + "/profiles", { signal });
    return catalog?.profiles?.find((profile) => profile.id === id)?.kind;
  } catch {
    return undefined;
  }
}

/** The reason of a failed turn (502) the screen has words of its own for; any other error names none. */
function turnFailure(error: ApiError) {
  if (error.status !== 502) return undefined;
  return error.reason === "limit" || error.reason === "sign_in" ? error.reason : undefined;
}

export function problem(error: unknown, words: Wording = wording()) {
  if (error instanceof ApiError) {
    if (error.code === "machine-offline") return words.machineOffline;
    if (error.code === "machine-update") return words.machineUpdate;
    if (error.code?.startsWith("client_update_")) return words.clientDownload;
    if (error.status === 409 && error.reason === PROFILE_NOT_SUPPORTED) return words.notSupported;
    // A failed turn says why, at the same 502 as a provider gone.
    const why = turnFailure(error);
    if (why) return why === "limit" ? words.limit : words.revoked;
    // The client's own words already say it better than its status would.
    if (Object.values(words).includes(error.message)) return error.message;
    switch (error.status) {
      case 400:
        return words.invalid;
      case 401:
        return words.revoked;
      case 403:
        return words.denied;
      case 409:
        // A repeat of a letter whose earlier turn gave no reply: waiting does not help, so not "busy".
        if (error.code === "outcome_unknown") return words.outcomeUnknown;
        return /профил/i.test(error.message) || error.message === words.changed ? words.changed : words.busy;
      case 413:
        return words.size;
      case 429:
        return words.limit;
      case 503:
        // The server's one answer to work asked for during a company pause.
        return error.message === PAUSED ? words.paused : words.unavailable;
      default:
        return words.unavailable;
    }
  }
  return error instanceof Error && Object.values(words).includes(error.message)
    ? error.message
    : words.failed;
}
export type Msg = { role: "user" | "assistant"; text: string };

/**
 * What this client itself refuses of a turn, or finds empty in its answer, is an answer and not a missing
 * connection: an ApiError with the status such an answer of the server has, and the client's own words.
 */
const own = (status: 400 | 413 | 502, words: string) => new ApiError(status, words);

/** The platform's ApiError keeps the server's reason (c2afb4d7); read only when it is a string. */
const reasoned = (error: ApiError) => "reason" in error && typeof Reflect.get(error, "reason") === "string";

export async function request<T>(url: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  try {
    return await api<T>(
      url,
      body === undefined ? { signal } : { method: "POST", body: JSON.stringify(body), signal },
    );
  } catch (error) {
    if (error instanceof ApiError)
      // A refusal with its reason (a reviewer's turn refused before the model) goes on as it is: never "busy".
      throw (error.status === 409 && error.message === OWNER_ACTION_REQUIRED) || (reasoned(error) && !turnFailure(error))
        ? error
        : new ApiError(error.status, problem(error), error.code, error.files, error.reason);
    if (error instanceof TypeError && !signal?.aborted) throw Error(wording().offline);
    throw error;
  }
}

export function selectedProfile(catalog: Catalog, kind: Kind, id?: string): Profile {
  const current = catalog?.profiles?.find((p) => p.id === catalog.active);
  if (!current?.id || (current.kind !== kind && !(kind==="custom_api"&&current.kind==="api")) || (id !== undefined && id !== current.id)) {
    throw Error(wording().changed);
  }
  return current;
}

/** The answer of a sign-in whose program is being fetched on the computer: asking again is how it goes on. */
export type Fetching = { status: "fetching"; client: string; version: string };

export async function signIn(base: string, session: Ticket, signal: AbortSignal, told: (now?: Fetching) => void, every = 2000): Promise<Auth> {
  try {
    for (;;) {
      const login = await request<Auth | Fetching>(base + "/login", session, signal);
      signal.throwIfAborted();
      if (login.status !== "fetching") return login;
      told(login);
      await new Promise((done) => setTimeout(done, every));
      signal.throwIfAborted();
    }
  } finally {
    told();
  }
}

/** The profile a finished sign-in went into. This computer's screen holds it to the selection; on another computer the
 * selection is its owner's and does not move, so there the profile is only looked for by its id. */
export function signedInProfile(base: string, catalog: Catalog, kind: Kind, id: string): Profile {
  return selectedProfile(base === endpoint ? catalog : { ...catalog, active: id }, kind, id);
}

/** A chat turn: the reply's text, and what the server says of handing the task's work in (F91). */
export type ChatTurn = { text: string; handIn?: HandIn };

/** The reply as a string, as it always was: chatTurnAt's text (one request, the same checks and errors). */
export async function chatAt(...args: Parameters<typeof chatTurnAt>): Promise<string> {
  return (await chatTurnAt(...args)).text;
}

/**
 * One chat turn: one /chat request; the reply's text and, when the server sent it, the task's handIn. The turn is
 * paid for, so a handIn that cannot be read never costs the text: it reads as refused (invalid_answer), never a
 * success.
 */
export async function chatTurnAt(
  base: string,
  profileId: string,
  prompt: string,
  history: readonly Msg[] = [],
  prefs?: Preferences,
  signal?: AbortSignal,
  agentId?:string,
  displayMessage?: string,
  responseSchema?: ReplySchema,
  /** The id of the letter this reply is for: the server never asks the model twice for it. */
  requestId?: string,
  /** Only the executor's turn on a task names it, always with the agent who takes the turn. */
  taskId?: string,
  /** F91: whose turn on the task: the executor's work (default) or the reviewer's, which never enters the author's copy. Only with `taskId`. */
  taskTurn?: "work" | "review",
): Promise<ChatTurn> {
  if (!isProviderEndpoint(base)) throw Error(wording().denied);
  if(agentId!==undefined&&!/^[a-zA-Z0-9_-]{1,100}$/.test(agentId))throw Error(wording().missing);
  if (taskId !== undefined && (agentId === undefined || !taskId || [...taskId].length > 100 || [...taskId].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)))
    throw Error(wording().missing);
  if (taskTurn !== undefined && (taskId === undefined || (taskTurn !== "work" && taskTurn !== "review"))) throw Error(wording().missing);
  if (!profileId?.trim() || profileId.length > 64) throw Error(wording().missing);
  if (!prompt.trim() || [...prompt].length > maxMessage) throw own(400, wording().message);
  // A paid turn is never sent without the id that guards it against being asked twice: a bad one fails here.
  if (requestId !== undefined && (!requestId || requestId.length > requestIdMax || controlled(requestId)))
    throw own(400, wording().message);
  // Match the CLI's retained history and bound the UTF-8 body, keeping the newest turns.
  const payload = {
    message: prompt,
    displayMessage: displayMessage === prompt ? undefined : displayMessage,
    expectedProfile: profileId,
    agentId,
    history: [] as Msg[],
    model: prefs?.model,
    effort: prefs?.effort,
    language: typeof document === "undefined" ? undefined : language(),
    responseSchema,
    requestId,
    taskId,
    taskTurn,
  };
  const encoder = new TextEncoder();
  let bytes = encoder.encode(JSON.stringify(payload)).length;
  if (bytes > maxPayload) throw own(413, wording().size);
  let remaining = 32000;
  for (const entry of history.slice(-12).reverse()) {
    if (entry.role !== "assistant" && entry.role !== "user") throw own(400, wording().message);
    const count = [...entry.text].length;
    if (count > maxMessage || count > remaining) break;
    const line = { role: entry.role, text: entry.text };
    bytes += encoder.encode(JSON.stringify(line)).length + (payload.history.length ? 1 : 0);
    remaining -= count;
    if (bytes > maxPayload) break;
    payload.history.unshift(line);
  }
  // The server checks expectedProfile under the same lock it uses to charge a
  // call. Do not select another profile or retry a possibly billable request.
  const data = await request<{ reply?: unknown; handIn?: unknown }>(base + "/chat", payload, signal).catch(async (error) => {
    // Refused before anything was sent: the words name the reason by the profile's kind. The chat is never sent again.
    if (error instanceof ApiError && error.status === 409 && error.reason === PROFILE_NOT_SUPPORTED) {
      throw new ApiError(error.status, notSupported(await kindOf(base, profileId, signal)), error.code, error.files, error.reason);
    }
    if (error instanceof ApiError && error.status === 400 && (prefs?.model || prefs?.effort)) {
      throw new ApiError(error.status, wording().model);
    }
    throw error;
  });
  if (typeof data?.reply !== "string" || !data.reply.trim()) throw own(502, wording().noReply);
  const text = data.reply.trim();
  if (data.handIn === undefined) return { text };
  return { text, handIn: parseHandIn(data.handIn) ?? { outcome: "refused", reason: "invalid_answer" } };
}

export function pollDevice<T extends Auth = Login>(
  base: string,
  receive: (login: T) => void | Promise<void>,
  fail: (reason: unknown) => void,
  ticket?: Ticket,
) {
  if (!isProviderEndpoint(base)) throw Error(wording().denied);
  const controller = new AbortController();
  let timer: number;
  let conflicts = 0;
  // The server's term of a sign-in (`login.rs` EXPIRY).
  const until = Date.now() + 10 * 60_000;
  const tick = async () => {
    let answered = false;
    try {
      const response = await request<T>(
        base + (ticket ? "/login/check" : "/login"),
        ticket,
        controller.signal,
      );
      if (controller.signal.aborted) return;
      answered = true;
      await receive(response);
      conflicts = 0;
      if (response.status !== "waiting" || controller.signal.aborted) return;
    } catch (error) {
      if (controller.signal.aborted) return;
      const status = (error as { status?: number })?.status;
      // A lost request or the server's trouble (a pause too) says nothing of the sign-in: asked again while it can
      // still be alive. An answer that could not be taken in (no status) is not asked for again.
      if ((status === undefined ? !answered : status >= 500) && Date.now() < until) {
        timer = window.setTimeout(tick, 5000);
        return;
      }
      if (status !== 409 || ++conflicts >= 3) {
        fail(error);
        return;
      }
    }
    timer = window.setTimeout(tick, 2000);
  };
  timer = window.setTimeout(tick, 2000);
  return () => {
    controller.abort();
    window.clearTimeout(timer);
  };
}
