import { useCallback, useEffect, useRef, useState } from "react";
import type { WorldSnapshot } from "../../contract/world";
import { api } from "#api";

export const LIFE_ID = "directions/ship/routines";
export const LIFE_ENDPOINT = `/api/${LIFE_ID}`;
const LIFE_POLL_MS = 1_500;

/** Keep the newest snapshot: a slow response never replaces a fresher one. */
export function newer(current: WorldSnapshot | undefined, next: WorldSnapshot | undefined) {
  if (!next) return current;
  if (!current) return next;
  return next.revision >= current.revision ? next : current;
}

/**
 * Only the visible bridge polls. The member profile reuses the latest snapshot.
 */
export function useLife(enabled: boolean, hosted = false) {
  const scene = useRuntime(hosted);
  const [snapshot, setSnapshot] = useState<WorldSnapshot>();
  const [error, setError] = useState("");
  const latest = useRef<WorldSnapshot>(undefined);

  const accept = useCallback((next: WorldSnapshot | undefined) => {
    const chosen = newer(latest.current, next);
    if (chosen === latest.current) return;
    latest.current = chosen;
    setSnapshot(chosen);
  }, []);

  useEffect(() => {
    if (!enabled || scene) return;
    let timer: number | undefined;
    let current: AbortController | undefined;
    const refresh = () => {
      current?.abort();
      clearTimeout(timer);
      if (document.hidden) return;
      const controller = new AbortController();
      current = controller;
      const since = latest.current?.revision;
      const path = since === undefined ? LIFE_ENDPOINT : `${LIFE_ENDPOINT}?since=${since}`;
      void api<WorldSnapshot | undefined>(path, { signal: controller.signal })
        .then((value) => {
          if (controller.signal.aborted) return;
          accept(value);
          setError("");
        })
        .catch((cause: unknown) => {
          if (!controller.signal.aborted) setError(cause instanceof Error ? cause.message : String(cause));
        })
        .finally(() => {
          if (!controller.signal.aborted) timer = window.setTimeout(refresh, LIFE_POLL_MS);
        });
    };
    document.addEventListener("visibilitychange", refresh);
    refresh();
    return () => {
      document.removeEventListener("visibilitychange", refresh);
      current?.abort();
      clearTimeout(timer);
    };
  }, [enabled, accept, scene]);

  /** The captain's explicit 3D order pauses that person's chores at a step boundary. */
  const hold = useCallback((id: string, held: boolean) => {
    void api(`${LIFE_ENDPOINT}/hold`, {
      method: "POST",
      body: JSON.stringify({ id, hold: held }),
    }).catch(() => undefined);
  }, []);

  return { snapshot: scene ? undefined : snapshot, error, accept, hold, scene };
}

/** Whether the life snapshot has this member among its people. */
export function hasPerson(snapshot: WorldSnapshot | undefined, id: string): boolean {
  return !!snapshot?.people.some((p) => p.id === id);
}

type Runtime = {
  aliases?: Record<string, string>;
  enabled: boolean;
  ready?: boolean;
  version?: string;
  reason?: string;
};
const root = LIFE_ENDPOINT + "/scene/";
const loading = { root, version: undefined, aliases: undefined, refresh: undefined, problem: undefined };

/** Mount a local preview only when the operator has no shared scene configured. */
function useRuntime(hosted: boolean) {
  const [runtime, setRuntime] = useState<Runtime>();
  const [revision, bump] = useState(0);
  // Also the bridge's "try again": the server starts a download that failed anew.
  const refresh = useCallback(() => {
    void api(LIFE_ENDPOINT + "/runtime", { method: "POST" })
      .catch(() => {})
      .then(() => bump((n) => n + 1));
  }, []);
  useEffect(() => {
    if (!hosted) return;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number;
    async function check() {
      try {
        const data = await api<Runtime>(LIFE_ENDPOINT + "/runtime", { signal });
        if (signal.aborted) return;
        setRuntime(data);
        if (data.enabled === false || data.ready) return;
      } catch {
        if (signal.aborted) return;
        setRuntime({ enabled: true, reason: "offline" });
      }
      timer = window.setTimeout(check, 3000);
    }
    void check();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [hosted, revision]);
  if (!hosted || runtime?.enabled === false) return undefined;
  if (!runtime || runtime.reason === "starting") return loading;
  return { root, version: runtime.version, problem: runtime.reason, aliases: runtime.aliases, refresh };
}
