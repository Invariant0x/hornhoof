// The part every state view with actions repeats: the revision and the server's pause it read, the failure it shows
// and whether an action is under way, over `ViewCalls` (one read, one action at a time). The view keeps its own data,
// its actions and its texts.
import { useEffect, useMemo, useState } from "react";
import { ViewCalls } from "../api";

/** The shared part of a view's state answer. */
export type Revisioned = { revision: number; paused?: boolean };

/** Where the shared part goes: React's setters in a view, plain recorders in a test. */
export type ActionState = {
  revision(value: number): void;
  paused(value: boolean): void;
  error(text: string): void;
  busy(on: boolean): void;
};

/** How a view reads its state: `fetch` and `show` keep their identity across renders (a module function, a callback). */
export type ViewRead<T extends Revisioned> = {
  fetch(signal?: AbortSignal): Promise<T>;
  show(state: T): void;
};

/**
 * The read and the action runner of one view. A failure shows its message (`failed` when it has none). An action
 * clears the last failure and is busy until it ends; when it fails, the state is read again.
 */
export function viewActions<T extends Revisioned>(
  calls: ViewCalls,
  state: ActionState,
  read: ViewRead<T>,
  failed: string,
) {
  const fail = (error: unknown) => state.error(error instanceof Error ? error.message : failed);
  const load = (signal?: AbortSignal) =>
    calls.read(
      signal,
      read.fetch,
      (answer) => {
        state.revision(answer.revision);
        state.paused(Boolean(answer.paused));
        read.show(answer);
      },
      fail,
    );
  const runAction = (action: (signal: AbortSignal) => Promise<void>) =>
    calls.run(action, {
      started: () => {
        state.busy(true);
        state.error("");
      },
      failed: fail,
      ended: () => state.busy(false),
      reload: load,
    });
  return { load, runAction };
}

/**
 * `viewActions` in a React view: reads the state when the view appears (again when `refreshKey` or the failure text
 * changes) and stops everything when it goes. `calls.live` tells the view's own callbacks whether it is still shown.
 */
export function useViewActions<T extends Revisioned>(read: ViewRead<T>, failed: string, refreshKey?: unknown) {
  const [calls] = useState(() => new ViewCalls());
  const [revision, setRevision] = useState(0);
  const [serverPaused, setServerPaused] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const { fetch, show } = read;
  const { load, runAction } = useMemo(
    () =>
      viewActions(
        calls,
        { revision: setRevision, paused: setServerPaused, error: setError, busy: setBusy },
        { fetch, show },
        failed,
      ),
    [calls, fetch, show, failed],
  );
  useEffect(() => {
    // Closing the view's calls drops an action under way without ending it.
    setBusy(false);
    return calls.open(load);
  }, [calls, load, refreshKey]);
  return { calls, revision, setRevision, serverPaused, error, busy, runAction };
}
