import type { Directory, Member } from "@contract";
import type { PendingConsent, ResolveRecipient, RouteIntent } from "./chatAction";
import type { MeetingAction } from "./meeting";

/** What the team log asks of the crew and the inbox to decide a consent; the host passes their functions. */
export type ConsentPorts = {
  /** The connected account of an agent, if it has one. */
  activeAccount(directory: Directory, member?: Member): unknown;
  isConnectedAgent(directory: Directory, id: string): boolean;
  /** Who a letter of this intent from the sender would reach (the inbox's route). */
  resolveRecipient: ResolveRecipient;
};

/** Why a confirmation sends nothing, when it is known:
    - `route_changed`: a question for a decision now routes elsewhere than the recipient shown; it needs a new
      confirmation, and neither the old nor the new recipient gets it;
    - `sender_gone`: the sender is excluded or no longer in the crew; `recipient_gone`: the recipient of a
      decision is excluded (a clarification refuses as before, without a reason);
    - `invalid`: the stored proposal is not whole. */
export type ConsentRefusal = "route_changed" | "sender_gone" | "recipient_gone" | "invalid";

/** What a confirmed consent does; `unavailable` when its actor or recipients can no longer act. */
export type ConsentPlan =
  | { kind: "unavailable"; reason?: ConsentRefusal }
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
  if (!actor || actor.excluded) return { kind: "unavailable", reason: "sender_gone" };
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
      const intent = storedIntent(consent);
      if (!intent) return { kind: "unavailable", reason: "invalid" };
      const route = ports.resolveRecipient(directory, consent.actorId, intent);
      // A decision goes only where the captain saw it go: the same recipient by the same route, or nowhere.
      if (intent.kind === "decision" && (!route.ok || route.recipient.id !== consent.recipientId || route.mode !== consent.route)) {
        return { kind: "unavailable", reason: "route_changed" };
      }
      // A clarification is refused as before, with no reason of its own.
      if (!route.ok) return { kind: "unavailable" };
      if (route.recipient.excluded) return intent.kind === "decision" ? { kind: "unavailable", reason: "recipient_gone" } : { kind: "unavailable" };
      if (route.recipient.kind !== "agent" || !ports.activeAccount(directory, route.recipient)) {
        return { kind: "unavailable" };
      }
      return { kind: "direct", recipientId: route.recipient.id };
    }
  }
}

/** The intent a stored direct proposal carries, or nothing when it is not whole. Without one (a clarification, or a
    proposal stored before intents) it is a clarification to the recipient, as before; anything else refuses. */
export function storedIntent(consent: Extract<PendingConsent, { kind: "direct" }>): RouteIntent | undefined {
  const to = typeof consent.recipientId === "string" ? consent.recipientId.trim() : "";
  if (!to) return undefined;
  const value = consent.intent;
  if (value === undefined) return { kind: "clarification", to };
  if (typeof value !== "object" || value === null || Array.isArray(value) || !("kind" in value)) return undefined;
  const keys = Object.keys(value).length;
  if (value.kind === "decision" && keys === 1) return { kind: "decision" };
  if (value.kind === "clarification" && keys === 2 && "to" in value && value.to === to) return { kind: "clarification", to };
  return undefined;
}

/** The words for a refusal the team log knows; others (and none) are the host's own `fallback`. */
export type RefusalWords = { routeChanged?: string; senderGone?: string; recipientGone?: string; consentInvalid?: string };

/** What the captain reads when a confirmation sends nothing. */
export function refusalText(plan: ConsentPlan, words: RefusalWords, fallback: string): string {
  if (plan.kind !== "unavailable" || !plan.reason) return fallback;
  const said = {
    route_changed: words.routeChanged,
    sender_gone: words.senderGone,
    recipient_gone: words.recipientGone,
    invalid: words.consentInvalid,
  }[plan.reason];
  return said ?? fallback;
}

const REFUSED: ReadonlySet<string> = new Set<ConsentRefusal>(["route_changed", "sender_gone", "recipient_gone", "invalid"]);

/** Whether a confirmation refused the proposal for good: a known refusal. The host then closes it and never
    confirms it again. `unavailable` without a reason is a passing fault (an agent offline) and is not stale. */
export function isStale(plan: ConsentPlan): boolean {
  return plan.kind === "unavailable" && plan.reason !== undefined && REFUSED.has(plan.reason);
}
