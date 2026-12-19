import type { Directory, Member } from "@contract";
import type { PendingConsent } from "./chatAction";
import type { MeetingAction } from "./meeting";

/** What the team log asks of the crew and the inbox to decide a consent; the host passes their functions. */
export type ConsentPorts = {
  /** The connected account of an agent, if it has one. */
  activeAccount(directory: Directory, member?: Member): unknown;
  isConnectedAgent(directory: Directory, id: string): boolean;
  /** Who a direct message from the sender would reach. */
  resolveRecipient(
    directory: Directory,
    senderId: string,
    recipientId?: string,
  ): { ok: true; recipient: Member } | { ok: false };
};

/** What a confirmed consent does; `unavailable` when its actor or recipients can no longer act. */
export type ConsentPlan =
  | { kind: "unavailable" }
  | { kind: "schedule" }
  | { kind: "meeting"; ids: readonly string[] | undefined; options: { initialMessageId?: string; initialMessage?: string; action?: MeetingAction } }
  | { kind: "direct"; recipientId: string };

/** Decides what confirming the consent does for this crew: who may be reached, who is asked, which meeting opens. */
export function planConsent(
  consent: PendingConsent,
  directory: Directory,
  meetingIds: readonly string[],
  ports: ConsentPorts,
): ConsentPlan {
  const actor = directory.members.find((m) => m.id === consent.actorId && m.kind === "agent");
  const invited =
    consent.kind === "invite" ? consent.agentIds : consent.kind === "gather" ? consent.initialIds : [];
  if (!actor || !ports.activeAccount(directory, actor) || invited.some((id) => !ports.isConnectedAgent(directory, id))) {
    return { kind: "unavailable" };
  }
  switch (consent.kind) {
    case "schedule":
      return { kind: "schedule" };
    case "gather":
      return { kind: "meeting", ids: consent.initialIds, options: { initialMessageId: consent.id } };
    case "invite":
      return {
        kind: "meeting",
        ids: undefined,
        options: { action: { id: consent.id, type: "invite", agentIds: consent.agentIds } },
      };
    case "ask": {
      const targets = meetingIds.length
        ? meetingIds
        : directory.members
            .filter((m) => m.kind === "agent" && Boolean(ports.activeAccount(directory, m)))
            .map((m) => m.id);
      if (!targets.length) return { kind: "unavailable" };
      return { kind: "meeting", ids: targets, options: { initialMessage: consent.text, initialMessageId: consent.id } };
    }
    case "direct": {
      const route = ports.resolveRecipient(directory, consent.actorId, consent.recipientId);
      if (!route.ok || route.recipient.kind !== "agent" || !ports.activeAccount(directory, route.recipient)) {
        return { kind: "unavailable" };
      }
      return { kind: "direct", recipientId: route.recipient.id };
    }
  }
}
