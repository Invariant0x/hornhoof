import { useEffect, useState } from "react";
import type { ClientVersion } from "@contract";
import { api, pollVisible } from "#api";

// F94: the client of `contract/clients.json`; the request is the captain's only.

const POLL = 60_000;

/** The versions of the installation at `base`, kept fresh. `enabled`: the captain. */
export function useClientVersions(base: string, enabled: boolean): readonly ClientVersion[] | undefined {
  const [state, set] = useState<{ base: string; clients: ClientVersion[] }>();
  useEffect(() => {
    if (!enabled) return;
    return pollVisible(POLL, async (signal) => {
      try {
        const { clients } = await api<{ clients: ClientVersion[] }>(base + "/client-versions", { signal });
        if (!signal.aborted) set({ base, clients });
      } catch {
        // Not the owner, a lost link: nothing new to show.
      }
    });
  }, [base, enabled]);
  return enabled && state?.base === base ? state.clients : undefined;
}
