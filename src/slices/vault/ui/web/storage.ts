import { api, ApiError } from "#api";
import { InvalidEnvelope, revision, storageName, Overflow } from "./cipher";

export type Snapshot = { revision: number; blob: string | null };
export type StorageScope = { hosted?: boolean; accountId?: string };
export class Conflict extends Error {}
export class SessionChanged extends Error {}
export class Unavailable extends Error {}
const path = "/api/workspace/vault/blob";

function checked(value: Snapshot): Snapshot {
  if (value.blob === null && value.revision === 0) return value;
  if (typeof value.blob !== "string" || revision(value.blob) !== value.revision)
    throw new InvalidEnvelope();
  return value;
}
export function sameSnapshot(a: Snapshot, b: Snapshot) {
  if (a.revision !== b.revision || a.blob !== b.blob) throw new Conflict();
}

export function repository({ hosted = false, accountId }: StorageScope) {
  const scope = hosted ? "account:" + accountId : "local:" + (accountId ?? "");
  const key = accountId ? storageName + "." + accountId : storageName;
  async function request<T>(signal: AbortSignal, body?: Snapshot) {
    if (!accountId) throw new SessionChanged();
    try {
      return await api<T>(path, {
        method: body ? "PUT" : "GET",
        headers: { "X-Vault-Account": accountId },
        body: body ? JSON.stringify(body) : undefined,
        signal,
      });
    } catch (e) {
      if (e instanceof ApiError) {
        if (e.status === 409) throw new Conflict();
        if (e.status === 401 || e.status === 403) throw new SessionChanged();
        if (e.status === 413 || e.status === 507) throw new Overflow();
      }
      throw new Unavailable();
    }
  }
  function local() {
    let blob: string | null;
    try {
      blob = localStorage.getItem(key);
    } catch {
      throw new Unavailable();
    }
    return { blob, revision: blob === null ? 0 : revision(blob) };
  }
  async function read(signal: AbortSignal) {
    signal.throwIfAborted();
    return hosted ? checked(await request<Snapshot>(signal)) : local();
  }
  async function commit(previous: Snapshot, blob: string, signal: AbortSignal) {
    signal.throwIfAborted();
    const next = { revision: previous.revision + 1, blob };
    checked(next);
    if (hosted) {
      const receipt = await request<{ revision: number }>(signal, { revision: previous.revision, blob });
      if (receipt.revision !== next.revision) throw new Conflict();
    } else {
      const write = () => {
        signal.throwIfAborted();
        sameSnapshot(previous, local());
        try {
          localStorage.setItem(key, blob);
        } catch (e) {
          if (e instanceof DOMException && e.name === "QuotaExceededError") throw new Overflow();
          throw new Unavailable();
        }
      };
      if (globalThis.navigator?.locks) await navigator.locks.request(key, { signal }, write);
      else write();
    }
    return next;
  }
  return { scope, key, read, commit, hosted };
}
export type Repository = ReturnType<typeof repository>;
