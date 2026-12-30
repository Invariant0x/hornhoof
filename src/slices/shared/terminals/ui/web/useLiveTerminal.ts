import { useMemo } from "react";
import type { Directory } from "@contract";
import { createLiveChannel, type TerminalRequest } from "./live";
import { resolve } from "./session";

/**
 * The terminal of the member selected in the roster: resolved from the directory and rebuilt only when what the agent
 * runs on changes.
 */
export function useLiveTerminal(team: Directory, selected: string, enabled: boolean, request?: TerminalRequest) {
  const bind = useMemo(() => createLiveChannel(request), [request]);
  const route = resolve(team, selected);
  const active = enabled && "subscription" in route ? route : undefined;
  const memberId = active?.member.id;
  const key = active?.key;
  return useMemo(() => {
    if (memberId && key) return bind({ memberId });
  }, [bind, memberId, key]);
}
