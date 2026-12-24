import type { Directory, Member } from "@contract";
import { activeAccount } from "./staffing";

/** Who a chat turn may reach: the agent, or why not (paused project, no access, agent without a connected account). */
export function chatGate(
  directory: Directory,
  agentId: string,
  state: { paused: boolean; canLink: boolean },
): { ok: true; actor: Member } | { ok: false; reason: "paused" | "noAccess" | "noSubscription" | "unavailable" } {
  if (state.paused) return { ok: false, reason: "paused" };
  if (!state.canLink) return { ok: false, reason: "noAccess" };
  const actor = directory.members.find((m) => m.id === agentId && m.kind === "agent");
  if (actor && !actor.subscriptionId) return { ok: false, reason: "noSubscription" };
  if (!actor || !activeAccount(directory, actor)) return { ok: false, reason: "unavailable" };
  return { ok: true, actor };
}
