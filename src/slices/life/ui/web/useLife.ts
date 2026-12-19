import { useCallback, useEffect, useRef, useState } from "react";
import type { LifeSnapshot } from "@contract";
import { api } from "#api";

export const LIFE_ENDPOINT = "/api/worlds/ship/routines";
const LIFE_POLL_MS = 1_500;

/** Keep the newest snapshot: a slow response never replaces a fresher one. */
export function newer(current: LifeSnapshot | undefined, next: LifeSnapshot | undefined) {
  if (!next) return current;
  if (!current) return next;
  return next.revision >= current.revision ? next : current;
}

/**
 * Polls the server crew simulation. The 3D scene and the Life panel share one
 * snapshot, so both show the same item, step and ship hour.
 */
export function useLife(enabled: boolean) {
  const [snapshot, setSnapshot] = useState<LifeSnapshot>();
  const [error, setError] = useState("");
  const latest = useRef<LifeSnapshot>(undefined);

  const accept = useCallback((next: LifeSnapshot | undefined) => {
    const chosen = newer(latest.current, next);
    if (chosen === latest.current) return;
    latest.current = chosen;
    setSnapshot(chosen);
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    let timer: number | undefined;
    const tick = async () => {
      const since = latest.current?.revision;
      try {
        const next = await api<LifeSnapshot | undefined>(
          since === undefined ? LIFE_ENDPOINT : `${LIFE_ENDPOINT}?since=${since}`,
        );
        if (stopped) return;
        accept(next);
        setError("");
      } catch (cause) {
        if (!stopped) setError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        if (!stopped) timer = window.setTimeout(tick, LIFE_POLL_MS);
      }
    };
    void tick();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [enabled, accept]);

  /** The captain's explicit 3D order pauses that person's chores at a step boundary. */
  const hold = useCallback((id: string, held: boolean) => {
    void api(`${LIFE_ENDPOINT}/hold`, {
      method: "POST",
      body: JSON.stringify({ id, hold: held }),
    }).catch(() => undefined);
  }, []);

  return { snapshot, error, accept, hold };
}

/** Whether the life snapshot has this member among its people. */
export function hasPerson(snapshot: LifeSnapshot | undefined, id: string): boolean {
  return !!snapshot?.people.some((p) => p.id === id);
}
