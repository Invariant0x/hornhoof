import { api, ApiError } from "#api";
import { wording, type Wording } from "./wording";

export const endpoint = "/api/shared/providers";
const machinePath = /^\/api\/shared\/machines\/[0-9a-f]{64}\/providers$/;
export function isProviderEndpoint(value: unknown): value is string {
  return typeof value === "string" && (value === endpoint || machinePath.test(value));
}
/** `codex_api`: Codex API, Codex with an OpenAI API key, a profile of its own. */
export type Kind = "plan" | "api" | "claude" | "kimi" | "antigravity" | "custom_api" | "glm" | "local_model" | "codex_api";
export type Profile = {
  id: string;
  name: string;
  kind: Kind;
};
export type Catalog = {
  active: string;
  profiles: Profile[];
  /** The window an Ollama runs the model just connected in, when it would not take a larger one. */
  window?: number;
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
export type Login = Waiting | { status: "connected" | "offline" } | { status: "failed"; reason?: "expired" | "refused" };
export type Auth = Login | ClaudePage;

/** The server's 409 while the CLI's own screen waits for its owner (contract 2/3b): passed on as it is. */
export const OWNER_ACTION_REQUIRED = "owner_action_required";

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
        // A joined computer of an older version sends no code: its words still say it.
        return error.code === "profile_changed" || /профил/i.test(error.message) || error.message === words.changed ? words.changed : words.busy;
      case 413:
        return words.size;
      case 429:
        return words.limit;
      case 503:
        // The server's one answer to work asked for during a company pause.
        return error.code === "paused" || ["Work is paused", "Работа на паузе"].includes(error.message) ? words.paused : words.unavailable;
      default:
        return words.unavailable;
    }
  }
  return error instanceof Error && Object.values(words).includes(error.message)
    ? error.message
    : words.failed;
}

export async function request<T>(url: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  try {
    return await api<T>(
      url,
      body === undefined ? { signal } : { method: "POST", body: JSON.stringify(body), signal },
    );
  } catch (error) {
    if (error instanceof ApiError)
      // A refusal with its reason goes on as it is: never "busy".
      throw (error.status === 409 && error.message === OWNER_ACTION_REQUIRED) || (error.reason !== undefined && !turnFailure(error))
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

export function pollDevice<T extends Auth = Login>(
  base: string,
  receive: (login: T) => void | Promise<void>,
  fail: (reason: unknown) => void,
  ticket: Ticket,
) {
  if (!isProviderEndpoint(base)) throw Error(wording().denied);
  const controller = new AbortController();
  let timer: number;
  let conflicts = 0;
  // The term of a sign-in.
  const until = Date.now() + 10 * 60_000;
  const tick = async () => {
    let answered = false;
    try {
      const response = await request<T>(base + "/login/check", ticket, controller.signal);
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
