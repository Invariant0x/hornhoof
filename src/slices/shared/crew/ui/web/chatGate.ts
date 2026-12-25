import type { Directory, Member } from "@contract";
/** The one rule of whether a letter to an agent may go: not in a paused project, not without the right, not to an
 *  agent without a subscription. An agent that cannot be asked right now is no refusal: its letter waits on the server. */
export function chatGate(
  directory: Directory,
  agentId: string,
  state: { paused: boolean; canLink: boolean },
): { ok: true; actor: Member } | { ok: false; reason: "paused" | "noAccess" | "noSubscription" | "unavailable" } {
  if (state.paused) return { ok: false, reason: "paused" };
  if (!state.canLink) return { ok: false, reason: "noAccess" };
  const actor = directory.members.find((m) => m.id === agentId && m.kind === "agent");
  if (actor && !actor.subscriptionId) return { ok: false, reason: "noSubscription" };
  if (!actor) return { ok: false, reason: "unavailable" };
  return { ok: true, actor };
}
