import { api, ApiError } from "#api";
import chatRequest from "../../contract/chat-request.json";
import { language, wording, type Wording } from "./wording";
import type { Member, ReplySchema } from "@contract";
type Preferences = Pick<Member, "model" | "effort">;

export const endpoint = "/api/workspace/providers";
export const maxMessage = 24_000;
const maxPayload = 65_536;
/** The id of a letter is at most this long (shared with the lender that checks it). */
const requestIdMax = chatRequest.requestIdMax;
const machinePath = /^\/api\/workspace\/machines\/[0-9a-f]{64}\/providers$/;
export function isProviderEndpoint(value: unknown): value is string {
  return typeof value === "string" && (value === endpoint || machinePath.test(value));
}
export type Kind = "plan" | "api" | "claude" | "kimi" | "antigravity" | "custom_api" | "glm" | "local_model";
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
  allowLocalModels?: boolean;
};
export function matchesKind(kind: Kind, actual: Kind): boolean {
  return kind === actual || (kind === "custom_api" && actual === "api");
}
export function canCreateProfile(base: string, catalog: Catalog | undefined, kind: Kind): boolean {
  if (!catalog || !isProviderEndpoint(base)) return false;
  if (base === endpoint) return true;
  return catalog.allowNew === true && (kind !== "local_model" || catalog.allowLocalModels === true);
}
export type Waiting = { status: "waiting"; url: string; code: string };
export type Ticket = { expectedProfile: string; attempt: string };
export type ClaudePage = { status: "waiting"; method: "claude"|"antigravity"; url: string; submitted: boolean };
export type Login = Waiting | { status: "connected" | "offline" | "failed" };
export type Auth = Login | ClaudePage;

/** The text of the server's 503 `paused` answer. */
export const PAUSED = "Работа на паузе";

export function problem(error: unknown, words: Wording = wording()) {
  if (error instanceof ApiError) {
    switch (error.status) {
      case 400:
        return words.invalid;
      case 401:
        return words.revoked;
      case 403:
        return words.denied;
      case 409:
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

export async function request<T>(url: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  try {
    return await api<T>(
      url,
      body === undefined ? { signal } : { method: "POST", body: JSON.stringify(body), signal },
    );
  } catch (error) {
    if (error instanceof ApiError) throw new ApiError(error.status, problem(error));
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

export function takeApiKey(field: HTMLInputElement, consent: boolean) {
  if (!consent) throw Error(wording().invalidKey);
  const key = field.value.trim();
  field.value = "";
  if (!/^[!-~]{1,4096}$/.test(key)) throw Error(wording().invalidKey);
  return key;
}

export async function chatAt(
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
): Promise<string> {
  if (!isProviderEndpoint(base)) throw Error(wording().denied);
  if(agentId!==undefined&&!/^[a-zA-Z0-9_-]{1,100}$/.test(agentId))throw Error(wording().missing);
  if (!profileId?.trim() || profileId.length > 64) throw Error(wording().missing);
  if (!prompt.trim() || [...prompt].length > maxMessage) throw Error(wording().message);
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
    requestId: requestId && requestId.length <= requestIdMax && ![...requestId].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127) ? requestId : undefined,
  };
  const encoder = new TextEncoder();
  let bytes = encoder.encode(JSON.stringify(payload)).length;
  if (bytes > maxPayload) throw Error(wording().size);
  let remaining = 32000;
  for (const entry of history.slice(-12).reverse()) {
    if (entry.role !== "assistant" && entry.role !== "user") throw Error(wording().message);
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
  const data = await request<{ reply?: unknown }>(base + "/chat", payload, signal).catch((error) => {
    if (error instanceof ApiError && error.status === 400 && (prefs?.model || prefs?.effort)) {
      throw new ApiError(error.status, wording().model);
    }
    throw error;
  });
  if (typeof data?.reply !== "string" || !data.reply.trim()) throw Error(wording().noReply);
  return data.reply.trim();
}

export async function consult(
  profileId: string,
  prompt: string,
  history?: Msg[],
  prefs?: Preferences,
): Promise<string> {
  return chatAt(endpoint, profileId, prompt, history, prefs);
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
  const tick = async () => {
    try {
      const response = await request<T>(
        base + (ticket ? "/login/check" : "/login"),
        ticket,
        controller.signal,
      );
      if (controller.signal.aborted) return;
      await receive(response);
      conflicts = 0;
      if (response.status !== "waiting" || controller.signal.aborted) return;
    } catch (error) {
      if (controller.signal.aborted) return;
      const status = (error as { status?: number })?.status;
      // A pause only delays the check: the sign-in goes on after the resume.
      if (status === 503 && (error as Error).message === wording().paused) {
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
