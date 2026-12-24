import { useCallback, useEffect, useState } from "react";

// A success confirmation is a quiet status, never an error: it does not block
// the screen, leaves after a short time and does not follow the captain to
// another view. Errors keep their own dismissible alert.
export const STATUS_MS = 4000;
export type Status = { text: string; view?: string };
const EMPTY: Status = { text: "" };

// A new status is pinned to the view it first appears in, after the action
// that raised it has finished navigating. Any later view clears it.
export function settleStatus(status: Status, view: string): Status {
  if (!status.text) return status;
  if (status.view === undefined) return { ...status, view };
  return status.view === view ? status : EMPTY;
}

export function useQuietStatus(view: string, ms = STATUS_MS) {
  const [status, setStatus] = useState<Status>(EMPTY);
  useEffect(() => {
    const next = settleStatus(status, view);
    if (next !== status) {
      setStatus(next);
      return;
    }
    if (!status.text) return;
    const timer = setTimeout(() => setStatus(EMPTY), ms);
    return () => clearTimeout(timer);
  }, [status, view, ms]);
  const announce = useCallback((text: string) => setStatus(text ? { text } : EMPTY), []);
  return [status, announce] as const;
}
