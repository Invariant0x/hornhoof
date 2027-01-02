import { useEffect, useState } from "react";
import { keepSame, pollVisible } from "#api";
import { useCopy } from "#locale";
import { fetchArkState, type Wreck } from "./client";
import { arkCopy, wreckLine } from "./labels";

const LOOK_MS = 10_000;

export type Voyage = {
  /** The company clock when the flight now counted began. */
  fromMs: number;
  wreck?: Wreck & { line: string };
};

/** The voyage of this ship. A wreck and the sailing on after it both come by the captain's word in a
 *  talk, so the open bridge keeps looking. */
export function useVoyage(enabled: boolean): Voyage {
  const copy = useCopy(arkCopy);
  const [seen, see] = useState<{ fromMs: number; wreck?: Wreck }>({ fromMs: 0 });
  useEffect(() => {
    if (!enabled) return;
    return pollVisible(LOOK_MS, async (signal) => {
      try {
        const state = await fetchArkState(signal);
        if (!signal.aborted) see(keepSame<typeof seen>({ fromMs: state.flightFromMs ?? 0, wreck: state.wreck ?? undefined }));
      } catch {
        // The next poll asks again.
      }
    });
  }, [enabled]);
  const { fromMs, wreck } = seen;
  return { fromMs, wreck: wreck && { ...wreck, line: wreckLine(copy, wreck.goal) } };
}
