import type { Directory, Member } from "@contract";

export type RouteResult =
  | {
      ok: true;
      mode: "direct" | "manager" | "first-officer";
      recipient: Member;
    }
  | {
      ok: false;
      reason:
        | "sender_not_found"
        | "recipient_not_found"
        | "recipient_gone"
        | "self"
        | "cycle"
        | "no_intent"
        | "no_route";
    };

/**
 * What the sender says the letter is (NEED §3): nothing is read from its text. A decision is routed up the
 * hierarchy; a clarification goes to the member it names.
 */
export type RouteIntent = { kind: "decision" } | { kind: "clarification"; to: string };

/**
 * The crew's own reads, passed by the host (crew `officerOf`, `goneIds`, `activeAccount`). Inbox does not decide
 * who the first officer is, who is aboard or whose account is active: it asks the crew's owner.
 */
export type CrewReads = {
  officer: (directory: Directory) => Member | undefined;
  gone: (directory: Directory) => readonly string[];
  confirmed: (directory: Directory, member: Member) => boolean;
};

/**
 * Whether a supervisor or officer may take a decision: aboard and, for an agent, with an account the crew confirms.
 * A person counts while aboard: the captain's open question (NEED §2), changed here and nowhere else.
 */
function takesDecisions(directory: Directory, member: Member, crew: CrewReads, gone: ReadonlySet<string>): boolean {
  if (gone.has(member.id)) return false;
  return member.kind === "agent" ? crew.confirmed(directory, member) : true;
}

function indexMembers(directory: Directory): Map<string, Member> {
  const byId = new Map<string, Member>();
  for (const member of directory.members) {
    byId.set(member.id, member);
  }
  return byId;
}

function hasChainCycle(startId: string, byId: ReadonlyMap<string, Member>): boolean {
  const seen = new Set<string>();
  let current: string | undefined = startId;

  while (current) {
    if (seen.has(current)) return true;
    seen.add(current);
    current = byId.get(current)?.managerId;
  }
  return false;
}

/**
 * Recipient resolution by the sender's explicit intent:
 * - a clarification (`{kind:"clarification"}`) goes to that member, never oneself, never
 *   one the crew excluded;
 * - a decision goes to the direct supervisor the crew confirms, else to the acting first officer (the crew's
 *   officer, aboard, confirmed, not the sender), else nowhere (`no_route`), after the hierarchy is checked for cycles;
 * - no intent is no route. Without the crew's reads a decision has no route rather than a guess.
 */
export function resolveRecipient(
  directory: Directory,
  senderId: string,
  intent?: RouteIntent,
  crew?: CrewReads,
): RouteResult {
  const byId = indexMembers(directory);
  const gone = new Set(crew ? crew.gone(directory) : []);
  const direct = intent?.kind === "clarification" ? intent.to.trim() : "";

  if (direct) {
    if (direct === senderId) {
      return { ok: false, reason: "self" };
    }
    const target = byId.get(direct);
    if (!target) {
      return { ok: false, reason: "recipient_not_found" };
    }
    if (gone.has(target.id)) {
      return { ok: false, reason: "recipient_gone" };
    }
    return {
      ok: true,
      mode: "direct",
      recipient: target,
    };
  }

  if (intent?.kind !== "decision") {
    return { ok: false, reason: "no_intent" };
  }

  const sender = byId.get(senderId);
  if (!sender) {
    return { ok: false, reason: "sender_not_found" };
  }

  if (hasChainCycle(sender.id, byId)) return { ok: false, reason: "cycle" };

  const noRoute: RouteResult = { ok: false, reason: "no_route" };
  if (!crew) return noRoute;

  const managerId = sender.managerId?.trim();
  const manager = managerId ? byId.get(managerId) : undefined;
  if (manager && takesDecisions(directory, manager, crew, gone)) {
    return {
      ok: true,
      mode: "manager",
      recipient: manager,
    };
  }

  const officer = crew.officer(directory);
  if (officer && officer.id !== sender.id && takesDecisions(directory, officer, crew, gone)) {
    return {
      ok: true,
      mode: "first-officer",
      recipient: officer,
    };
  }
  return noRoute;
}
