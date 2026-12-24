// MEDIA (F08): the client of the attachments API. The UI of the chat calls only these functions.
// Upload succeeds only when the server has stored the file; every refusal rejects with MediaError.

export const ENDPOINT = "/api/shared/message-media";

export type MediaRef = { id: string; name: string; type: string; size: number };

/** Largest attachment, as the server enforces it (50 MiB). */
export const MAX_MEDIA_BYTES = 50 * 1024 * 1024;

export class MediaError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
    this.name = "MediaError";
  }
}

/** `direct:<agent>`, `group:<department>` or `meeting:project` / `meeting:task/<id>`, as the server spells them. */
const THREAD = /^(?:(?:direct|group):[A-Za-z0-9_-]{1,64}|meeting:(?:project|task\/[A-Za-z0-9_-]{1,64}))$/;
const ID = /^[0-9a-f]{32}$/;

function threadOf(thread: string): string {
  if (!THREAD.test(thread)) throw new MediaError(400, "invalid_thread", "Разговор указан неверно");
  return encodeURIComponent(thread);
}

function idOf(id: string): string {
  if (!ID.test(id)) throw new MediaError(400, "invalid_media_id", "Неверный идентификатор вложения");
  return id;
}

/** Same-origin address of the file, for <img>, <video>, <audio> and a download link. */
export function mediaUrl(thread: string, id: string): string {
  return `${ENDPOINT}/${threadOf(thread)}/media/${idOf(id)}`;
}

async function refusal(res: Response): Promise<MediaError> {
  const value = await res.json().catch(() => null);
  const code = typeof value?.code === "string" ? value.code : res.status === 413 ? "media_too_large" : "media_failed";
  const message = typeof value?.error === "string" ? value.error : "Вложение не принято";
  return new MediaError(res.status, code, message);
}

function isMediaRef(v: unknown): v is MediaRef {
  if (!v || typeof v !== "object") return false;
  const r = v as Record<string, unknown>;
  return (
    typeof r.id === "string" &&
    ID.test(r.id) &&
    typeof r.name === "string" &&
    typeof r.type === "string" &&
    typeof r.size === "number" &&
    Number.isSafeInteger(r.size) &&
    r.size >= 0
  );
}

const request = (init: RequestInit): RequestInit => ({
  ...init,
  cache: "no-store",
  redirect: "error",
  mode: "same-origin",
  credentials: "same-origin",
});

/** Uploads one file into the conversation; resolves only after the server stored it. */
export async function uploadMedia(thread: string, file: File, signal?: AbortSignal): Promise<MediaRef> {
  const path = `${ENDPOINT}/${threadOf(thread)}/media`;
  if (file.size > MAX_MEDIA_BYTES) throw new MediaError(413, "media_too_large", "Файл больше 50 МБ");
  const headers = new Headers({
    Accept: "application/json",
    "X-Hornhoof": "bridge",
    "Content-Type": file.type || "application/octet-stream",
    "X-File-Name": encodeURIComponent(file.name),
  });
  const res = await fetch(path, request({ method: "POST", body: file, headers, signal }));
  if (res.status !== 201) throw await refusal(res);
  const value = await res.json().catch(() => null);
  if (!isMediaRef(value)) throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  return value;
}

/** Removes a draft attachment and frees its space; a repeat succeeds too. */
export async function removeMedia(thread: string, id: string): Promise<void> {
  const path = mediaUrl(thread, id);
  const headers = new Headers({ Accept: "application/json", "X-Hornhoof": "bridge" });
  const res = await fetch(path, request({ method: "DELETE", headers }));
  if (res.status !== 204) throw await refusal(res);
}

/** What the agent's CLI made of a sent file in its last turn with it. */
export type MediaDelivery = { cli: DeliveryCli; outcome: DeliveryOutcome };
export type DeliveryCli = "claude" | "kimi" | "antigravity" | "codex" | "opencode";
export type DeliveryOutcome = "received" | "voice_file" | "not_delivered";

function cliOf(v: unknown): DeliveryCli | undefined {
  return v === "claude" || v === "kimi" || v === "antigravity" || v === "codex" || v === "opencode" ? v : undefined;
}

function outcomeOf(v: unknown): DeliveryOutcome | undefined {
  return v === "received" || v === "voice_file" || v === "not_delivered" ? v : undefined;
}

function isObject(v: unknown): v is { [key: string]: unknown } {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** The outcome of a sent file (null: no turn has had it yet). Asked once a turn answered, never polled. */
export async function mediaDelivery(thread: string, id: string, signal?: AbortSignal): Promise<MediaDelivery | null> {
  const path = `${mediaUrl(thread, id)}/delivery`;
  const headers = new Headers({ Accept: "application/json" });
  const res = await fetch(path, request({ method: "GET", headers, signal }));
  if (res.status !== 200) throw await refusal(res);
  const value: unknown = await res.json().catch(() => null);
  if (!isObject(value)) throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  if (value.delivery === null) return null;
  const d = value.delivery;
  const cli = isObject(d) ? cliOf(d.cli) : undefined;
  const outcome = isObject(d) ? outcomeOf(d.outcome) : undefined;
  if (!cli || !outcome) throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  return { cli, outcome };
}

/** A file already sent in some conversation of the project. */
export type ProjectFile = MediaRef & { thread: string; atMs: number };

function isProjectFile(v: unknown): v is ProjectFile {
  if (!isMediaRef(v)) return false;
  const r = v as Record<string, unknown>;
  return typeof r.thread === "string" && THREAD.test(r.thread) && typeof r.atMs === "number";
}

/** The sent files of the project, newest first (the server gives at most 200). */
export async function listFiles(signal?: AbortSignal): Promise<ProjectFile[]> {
  const headers = new Headers({ Accept: "application/json" });
  const res = await fetch(`${ENDPOINT}/files`, request({ method: "GET", headers, signal }));
  if (res.status !== 200) throw await refusal(res);
  const value: unknown = await res.json().catch(() => null);
  const files = isObject(value) ? value.files : undefined;
  if (!Array.isArray(files) || !files.every(isProjectFile)) {
    throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  }
  return files;
}

/** A sent file as a new draft of this conversation; the server copies nothing. */
export async function takeFile(
  thread: string,
  source: { thread: string; id: string },
  signal?: AbortSignal,
): Promise<MediaRef> {
  const path = `${ENDPOINT}/${threadOf(thread)}/media/take`;
  threadOf(source.thread);
  const body = JSON.stringify({ thread: source.thread, id: idOf(source.id) });
  const headers = new Headers({ Accept: "application/json", "Content-Type": "application/json", "X-Hornhoof": "bridge" });
  const res = await fetch(path, request({ method: "POST", body, headers, signal }));
  if (res.status !== 201) throw await refusal(res);
  const value = await res.json().catch(() => null);
  if (!isMediaRef(value)) throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  return value;
}

/**
 * The file a pasted text points to, when the whole text is the address of an attachment of this project: the path
 * `mediaUrl` gives, or the same under this page's origin. Anything else (another origin, a query, a hash, `..`,
 * words around it) is ordinary text.
 */
export function fileLink(
  text: string,
  origin: string | undefined = globalThis.location?.origin,
): { thread: string; id: string } | undefined {
  const trimmed = text.trim();
  const path = origin && trimmed.startsWith(origin + "/") ? trimmed.slice(origin.length) : trimmed;
  if (!path.startsWith(ENDPOINT + "/")) return undefined;
  const found = /^([^/?#\s]+)\/media\/([0-9a-f]{32})$/.exec(path.slice(ENDPOINT.length + 1));
  const [, encoded, id] = found ?? [];
  if (encoded === undefined || id === undefined) return undefined;
  try {
    const thread = decodeURIComponent(encoded);
    return THREAD.test(thread) ? { thread, id } : undefined;
  } catch {
    return undefined;
  }
}

/** A file that stays in a conversation: made by an agent, or passed on to it. A task's card shows these. */
export type ThreadFile = MediaRef & { from: "made" | "used" };

const isThreadFile = (v: unknown): v is ThreadFile =>
  isMediaRef(v) && ((v as ThreadFile).from === "made" || (v as ThreadFile).from === "used");

/** The conversation's files that are there for good, the newest first. */
export async function threadFiles(thread: string, signal?: AbortSignal): Promise<ThreadFile[]> {
  const path = `${ENDPOINT}/${threadOf(thread)}/media`;
  const headers = new Headers({ Accept: "application/json" });
  const res = await fetch(path, request({ method: "GET", headers, signal }));
  if (res.status !== 200) throw await refusal(res);
  const value: unknown = await res.json().catch(() => null);
  const files = isObject(value) ? value.files : undefined;
  if (!Array.isArray(files) || !files.every(isThreadFile)) {
    throw new MediaError(res.status, "media_failed", "Некорректный ответ сервера");
  }
  return files;
}

/** A draft the owner put on a task stays with it. */
export async function keepMedia(thread: string, id: string): Promise<void> {
  const headers = new Headers({ Accept: "application/json", "X-Hornhoof": "bridge" });
  const res = await fetch(`${mediaUrl(thread, id)}/keep`, request({ method: "POST", headers }));
  if (res.status !== 204) throw await refusal(res);
}

/** The captain's files of a talk that stand on no task yet go with these tasks: references, not the bytes. */
export async function pinFiles(talk: string, tasks: readonly string[]): Promise<void> {
  const headers = new Headers({ Accept: "application/json", "Content-Type": "application/json", "X-Hornhoof": "bridge" });
  const path = `${ENDPOINT}/${threadOf(talk)}/media/pin`;
  const res = await fetch(path, request({ method: "POST", headers, body: JSON.stringify({ tasks }) }));
  if (res.status !== 204) throw await refusal(res);
}
