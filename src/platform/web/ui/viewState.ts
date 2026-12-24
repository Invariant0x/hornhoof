import { useCallback, useEffect, useRef, useState } from "react";
import { bounded, READ_LIMIT_MS } from "../api";

/** A screen with an initial snapshot needs no request. Close and parameter changes cancel the old read. */
export function useInitialLoad(ready: boolean, load: (signal: AbortSignal) => Promise<void>) {
  useEffect(() => {
    if (ready) return;
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [ready, load]);
}

/** A view can refresh quietly. Only its most recent read or an explicit change can replace the snapshot. */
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
  const request = useCallback(async (outer?: AbortSignal, quiet = false) => {
    if (quiet && pending.current) return;
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    const signal = outer ? AbortSignal.any([outer, controller.signal]) : controller.signal;
    if (!quiet) setLoading(true);
    try {
      const next = await read(bounded(signal, READ_LIMIT_MS));
      if (signal.aborted) return;
      commit(next);
      report("");
      onRead?.(next);
    } catch {
      if (!signal.aborted && !quiet) report(failure);
    } finally {
      if (pending.current === controller) pending.current = null;
      if (!signal.aborted && !quiet) setLoading(false);
    }
  }, [read, failure, onRead]);
  useInitialLoad(initial !== undefined, request);
  useEffect(() => () => pending.current?.abort(), [request]);
  const loadState = useCallback((quiet = false) => request(undefined, quiet), [request]);
  return { state, setState, loading, loadError, loadState };
}
