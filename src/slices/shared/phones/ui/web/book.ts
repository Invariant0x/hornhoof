// The phones of the screen: the project's registry and the phones seen near it that the project does not have, read
// again every few seconds.
import { pollVisible } from "#api";
import { useCallback, useEffect, useState } from "react";
import { add, lend, offered, problem, registered, type Offered, type Problem, type Registered } from "./client";

export type Failed = { id: string; problem: Problem };
export type Shelved = {
  phones: Registered[];
  nearby: Offered[];
  /** The card whose button is being carried out. */
  busy: string;
  failed?: Failed;
  /** False until the registry has been read once. */
  read: boolean;
  onLend: (id: string, lending: boolean) => void;
  onAdd: (found: Offered) => void;
  reread: () => void;
};

export function useShelf(paused: boolean): Shelved {
  const [phones, setPhones] = useState<Registered[]>();
  const [nearby, setNearby] = useState<Offered[]>([]);
  const [busy, setBusy] = useState("");
  const [failed, setFailed] = useState<Failed>();
  const [attempt, setAttempt] = useState(0);
  const reread = useCallback(() => setAttempt((n) => n + 1), []);
  useEffect(() => {
    if (paused) return;
    // A read that fails changes nothing: what is on the screen stays.
    return pollVisible(5000, (signal) =>
      Promise.allSettled([
        registered(signal).then((r) => !signal.aborted && setPhones(r.phones)),
        offered(signal).then((r) => !signal.aborted && setNearby(r)),
      ]),
    );
  }, [paused, attempt]);
  const run = useCallback(
    async (id: string, work: () => Promise<unknown>) => {
      setBusy(id);
      setFailed(undefined);
      try {
        await work();
      } catch (error) {
        setFailed({ id, problem: problem(error) });
      } finally {
        setBusy("");
        reread();
      }
    },
    [reread],
  );
  return {
    phones: phones ?? [],
    nearby,
    busy,
    failed,
    read: phones !== undefined,
    onLend: useCallback((id, lending) => void run(id, () => lend(id, lending)), [run]),
    onAdd: useCallback((found) => void run(found.ref, () => add(found.ref, found.model || "Android")), [run]),
    reread,
  };
}
