import { useCallback, useEffect, useRef, useState } from "react";
import type { WorldSnapshot } from "../../contract/world";
import { api, keepSame } from "#api";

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

/** Where the page finds the faces that the server names by member: files of this version of the world. */
export function facesAt(root: string, version?: string, faces?: Record<string, string>) {
  if (!version || !faces) return undefined;
  const query = "?v=" + encodeURIComponent(version);
  return Object.fromEntries(Object.entries(faces).map(([id, file]) => [id, root + "assets/" + file + query]));
}

type Runtime = {
  aliases?: Record<string, string>;
  faces?: Record<string, string>;
  enabled: boolean;
  ready?: boolean;
  version?: string;
  reason?: string;
};
const root = LIFE_ENDPOINT + "/scene/";
const loading = { root, version: undefined, aliases: undefined, faces: undefined, refresh: undefined, problem: undefined };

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
      const data = await api<Runtime>(LIFE_ENDPOINT + "/runtime", { signal })
        .catch((): Runtime => ({ enabled: true, reason: "offline" }));
      if (signal.aborted) return;
      // Who is aboard changes while the world runs. An open view looks after its own connection,
      // so only another ready answer replaces a ready one.
      setRuntime((now) => (now?.ready && !data.ready ? now : keepSame(data)(now as Runtime)));
      if (data.enabled !== false) timer = window.setTimeout(check, 3000);
    }
    void check();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [hosted, revision]);
  if (!hosted || runtime?.enabled === false) return undefined;
  if (!runtime || runtime.reason === "starting") return loading;
  const faces = facesAt(root, runtime.version, runtime.faces);
  return { root, version: runtime.version, problem: runtime.reason, aliases: runtime.aliases, faces, refresh };
}
