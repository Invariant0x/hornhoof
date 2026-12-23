import { api, apiWrite } from "#api";

export const ENDPOINT = "/api/shared/task-copies";
const TIMEOUT_MS = 15_000;
/** Fetching, checking and sending talk to Git and the remote: they may take minutes. */
const GIT_TIMEOUT_MS = 11 * 60_000;

const bounded = (signal: AbortSignal | undefined, ms: number): AbortSignal =>
  signal ? AbortSignal.any([signal, AbortSignal.timeout(ms)]) : AbortSignal.timeout(ms);

export type CheckItem = { name: string; ok: boolean; detail: string };
export type Mark = { commit: string; at: number };
/** A receipt of the project's checks as it was delivered to assignments (the record's `checks`). */
export type Receipt = { run: string; seq: number; commit: string; round: number; result: string; at: number };
export type TaskCopy = {
  taskId: string;
  departmentId: string;
  repositoryId: string;
  url: string;
  base: string;
  folder: string;
  branch: string;
  preparedAt: number;
  check?: { head: string; passed: boolean; items: CheckItem[]; at: number } | null;
  integrated?: Mark | null;
  /** The delivered receipt of the project's checks, when one was delivered. */
  checks?: Receipt | null;
  /** The state of the project's checks the server reads from its files: none | running | expired | waits |
   * delivered:<result> | refused:receipt_stale. */
  checkRun?: string;
  sent?: Mark | null;
  removedAt?: number | null;
  /** Why it was removed when not by the owner's hand: to free space. */
  removedWhy?: "space";
};
export type CopyStatus = { present: boolean; head: string; baseHead: string; ahead: number; uncommitted: string[] };
export type CopyReview = { commits: string[]; files: string[] };

const path = (task: string, step = "") => `${ENDPOINT}/${encodeURIComponent(task)}${step}`;

export function fetchCopies(signal?: AbortSignal): Promise<{ revision: number; copies: TaskCopy[] }> {
  return api(ENDPOINT, { signal: bounded(signal, TIMEOUT_MS) });
}

/** One task's copy and its status (the server's show); 404 `no_copy` when the task has none. */
export function fetchCopy(task: string, signal?: AbortSignal): Promise<{ revision: number; copy: TaskCopy; status: CopyStatus }> {
  return api(path(task), { signal: bounded(signal, TIMEOUT_MS) });
}

export function prepareCopy(task: string, signal?: AbortSignal): Promise<{ copy: TaskCopy; status: CopyStatus }> {
  return apiWrite(path(task, "/prepare"), { method: "POST", signal: bounded(signal, GIT_TIMEOUT_MS) });
}

export function reviewCopy(task: string, signal?: AbortSignal): Promise<{ review: CopyReview }> {
  return api(path(task, "/review"), { signal: bounded(signal, GIT_TIMEOUT_MS) });
}

export function checkCopy(task: string, signal?: AbortSignal): Promise<{ check: NonNullable<TaskCopy["check"]> }> {
  return apiWrite(path(task, "/check"), { method: "POST", signal: bounded(signal, GIT_TIMEOUT_MS) });
}

export function integrateCopy(task: string, signal?: AbortSignal): Promise<{ integrated: Mark }> {
  return apiWrite(path(task, "/integrate"), { method: "POST", signal: bounded(signal, GIT_TIMEOUT_MS) });
}

/** The receipt of the task's last finished run goes to assignments (its own step, or first inside send). */
export function deliverCopy(task: string, signal?: AbortSignal): Promise<{ outcome: "delivered" | "unchanged"; checks: Receipt }> {
  return apiWrite(path(task, "/deliver"), { method: "POST", signal: bounded(signal, GIT_TIMEOUT_MS) });
}

export function sendCopy(task: string, signal?: AbortSignal): Promise<{ outcome: "sent" | "unchanged"; sent: Mark | null }> {
  return apiWrite(path(task, "/send"), { method: "POST", signal: bounded(signal, GIT_TIMEOUT_MS) });
}

/** Build output let go with the agent's clone (R4): a folder at its top, and the files and bytes in it the commit did not hold. */
export type SkippedOutput = { dir: string; files: number; bytes: number };

export function removeCopy(task: string, signal?: AbortSignal): Promise<{ copy: TaskCopy; skipped: SkippedOutput[] }> {
  return apiWrite(path(task), { method: "DELETE", signal: bounded(signal, GIT_TIMEOUT_MS) });
}
