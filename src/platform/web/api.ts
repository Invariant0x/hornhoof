export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}
export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (!path.startsWith("/api/")) throw new Error("Неизвестный адрес запроса");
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
  if (!res.ok)
    throw new ApiError(
      res.status,
      typeof value?.error === "string" ? value.error : "Запрос отклонён. Проверьте доступ.",
    );
  if (!value) throw new ApiError(res.status, "Нет ответа от приложения.");
  return value as T;
}

/** The addresses whose state writes wait out a full disk (507) and retry; the host's composition table names them. */
let storageWrites: RegExp | undefined;
export function allowStorageWrites(routes: RegExp) {
  storageWrites = routes;
}
let storageWaiters = 0;
const storageListeners = new Set<(waiting: boolean) => void>();

function storageWaiting(delta: number) {
  const before = storageWaiters > 0;
  storageWaiters += delta;
  const now = storageWaiters > 0;
  if (before === now) return;
  for (const cb of storageListeners) {
    try {
      cb(now);
    } catch {
      // A broken subscriber must not block the write.
    }
  }
}

export function subscribeStorageWait(cb: (waiting: boolean) => void): () => void {
  storageListeners.add(cb);
  cb(storageWaiters > 0);
  return () => {
    storageListeners.delete(cb);
  };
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

// Only a real 507 on a known state write is retried, with the identical
// string body (carrying its revision). Everything else fails at once.
export async function apiWrite<T>(path: string, init: RequestInit): Promise<T> {
  const method = (init.method ?? "GET").toUpperCase();
  const retry =
    typeof init.body === "string" && (method === "POST" || method === "PUT") && !!storageWrites?.test(path);
  let delay = 1000;
  let waiting = false;
  try {
    for (;;) {
      try {
        return await api<T>(path, init);
      } catch (error) {
        if (!retry || !(error instanceof ApiError) || error.status !== 507) throw error;
      }
      if (!waiting) {
        waiting = true;
        storageWaiting(1);
      }
      await pause(delay, init.signal ?? undefined);
      delay = Math.min(delay * 2, 30000);
    }
  } finally {
    if (waiting) storageWaiting(-1);
  }
}
