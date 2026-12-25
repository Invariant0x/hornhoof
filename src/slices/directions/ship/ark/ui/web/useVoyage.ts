import { useEffect, useState } from "react";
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
    const controller = new AbortController();
    let timer: number | undefined;
    const look = () => {
      const again = () => {
        if (!controller.signal.aborted) timer = window.setTimeout(look, LOOK_MS);
      };
      if (document.hidden) return again();
      fetchArkState(controller.signal).then((state) => {
        see({ fromMs: state.flightFromMs ?? 0, wreck: state.wreck ?? undefined });
        again();
      }, again);
    };
    look();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [enabled]);
  const { fromMs, wreck } = seen;
  return { fromMs, wreck: wreck && { ...wreck, line: wreckLine(copy, wreck.goal) } };
}
