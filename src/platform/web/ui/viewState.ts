import { useCallback, useEffect, useRef, useState } from "react";
import { bounded, READ_LIMIT_MS } from "../api";

/** A screen with an initial snapshot needs no request; close and parameter changes cancel the old read.
 * A view can refresh quietly: only its most recent read or an explicit change can replace the snapshot. */
export function useViewState<T>(
  initial: T | undefined,
  read: (signal: AbortSignal) => Promise<T>,
  failure: string,
  onRead?: (snapshot: T) => void,
) {
  const [state, commit] = useState<T | null>(initial ?? null);
  const [loading, setLoading] = useState(initial === undefined);
  const [loadError, report] = useState("");
  const pending = useRef<AbortController | null>(null);
  const setState = useCallback((next: T) => {
    pending.current?.abort();
    pending.current = null;
    commit(next);
    setLoading(false);
    report("");
  }, []);
  const loadState = useCallback(async (quiet = false) => {
    if (quiet && pending.current) return;
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    if (!quiet) setLoading(true);
    try {
      const next = await read(bounded(controller.signal, READ_LIMIT_MS));
      if (controller.signal.aborted) return;
      commit(next);
      report("");
      onRead?.(next);
    } catch {
      if (!controller.signal.aborted && !quiet) report(failure);
    } finally {
      if (pending.current === controller) pending.current = null;
      if (!controller.signal.aborted && !quiet) setLoading(false);
    }
  }, [read, failure, onRead]);
  const ready = initial !== undefined;
  useEffect(() => {
    if (!ready) void loadState();
    return () => pending.current?.abort();
  }, [ready, loadState]);
  return { state, setState, loading, loadError, loadState };
}
