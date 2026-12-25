import { useEffect, useState } from "react";
import { fetchArkState, type Wreck } from "./client";

const LOOK_MS = 10_000;

/** The wreck of this ship, once there is one. It comes by the captain's word in a talk, so the open
 *  bridge looks until it is there; a wreck stands, and the looking ends with it. */
export function useWreck(enabled: boolean): Wreck | undefined {
  const [wreck, setWreck] = useState<Wreck>();
  useEffect(() => {
    if (!enabled || wreck) return;
    const controller = new AbortController();
    let timer: number | undefined;
    const look = () => {
      const again = () => {
        if (!controller.signal.aborted) timer = window.setTimeout(look, LOOK_MS);
      };
      if (document.hidden) return again();
      fetchArkState(controller.signal).then((state) => {
        if (state.wreck) setWreck(state.wreck);
        else again();
      }, again);
    };
    look();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [enabled, wreck]);
  return wreck;
}
