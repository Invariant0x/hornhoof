import { useMemo } from "react";
import type { Directory } from "@contract";
import { createLiveChannel, type LiveRequest } from "./live";
import { resolve } from "./session";

/**
 * The live console of the member selected in the roster: resolved from the directory, bound once to
 * `send` (how the host reaches the machine's provider API) and rebuilt only when the route changes.
 */
export function useLiveTerminal(team: Directory, selected: string, enabled: boolean, send: LiveRequest) {
  const bind = useMemo(() => createLiveChannel(send), [send]);
  const route = resolve(team, selected);
  const active = enabled && "subscription" in route ? route : undefined;
  const memberId = active?.member.id;
  const model = active?.member.model;
  const effort = active?.member.effort;
  const subscriptionId = active?.subscription.id;
  const profileId = active?.subscription.profileId;
  const ownerId = active?.owner.id;
  const machineId = active?.machine.id;
  const provider = active?.subscription.provider;
  return useMemo(() => {
    if (!memberId || !subscriptionId || !profileId || !ownerId || !machineId || !provider) return;
    return bind({ memberId, subscriptionId, profileId, ownerId, machineId, provider, model, effort });
  }, [bind, memberId, subscriptionId, profileId, ownerId, machineId, provider, model, effort]);
}
