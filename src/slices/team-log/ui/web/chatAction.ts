import type { Directory } from "@contract";
import { parseMeetingCommand } from "./meetingCommand";
import { plain, type DirectedReply, type Mode } from "./meeting";

/** What the chat rules need from other slices; the host supplies it (crew, inbox, schedules). */
export type ChatPorts = {
  leaders: (members: Directory["members"]) => readonly string[];
  isConnectedAgent: (directory: Directory, id: string) => boolean;
  resolveRecipient: (
    directory: Directory,
    senderId: string,
    directId?: string,
  ) => { ok: true; recipient: Directory["members"][number] } | { ok: false };
  parseSchedule: (raw: string) =>
    | { matched: false }
    | { matched: true; ok: false }
    | { matched: true; ok: true; order: string; minutes?: number; at?: string; timeZone?: string };
};

export type ScheduleProposal = {
  kind: "schedule";
  id: string;
  actorId: string;
  userInstruction: string;
  order: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
};

export type PendingConsent =
  | ScheduleProposal
  | { kind: "gather"; id: string; actorId: string; initialIds: readonly string[] }
  | { kind: "invite"; id: string; actorId: string; agentIds: readonly string[] }
  | { kind: "ask"; id: string; actorId: string; text: string }
  | { kind: "direct"; id: string; actorId: string; recipientId: string; text: string };

export type ChatActionResult =
  | { kind: "text"; text: string }
  | { kind: "consent"; proposal: PendingConsent }
  | { kind: "invalid" };

export type MeetingReplyResult = { ok: true; reply: DirectedReply } | { ok: false };

export function parseChatAction(
  raw: string,
  directory: Directory,
  actorId: string,
  userInstruction: string,
  requestId: string,
  ports: ChatPorts,
): ChatActionResult {
  const schedule = ports.parseSchedule(raw);
  if (schedule.matched) {
    if (!schedule.ok || !ports.isConnectedAgent(directory, actorId)) return { kind: "invalid" };
    return {
      kind: "consent",
      proposal: {
        kind: "schedule",
        id: requestId,
        actorId,
        userInstruction: plain(userInstruction),
        order: schedule.order,
        minutes: schedule.minutes,
        at: schedule.at,
        timeZone: schedule.timeZone,
      },
    };
  }

  const command = parseMeetingCommand(raw, directory, actorId, ports.leaders(directory.members));
  if (!command.ok) return { kind: "invalid" };

  switch (command.command.kind) {
    case "text":
      return { kind: "text", text: command.command.text };
    case "gather": {
      const ids = command.command.props.initialIds;
      if (!ids.length || !ids.every((id) => ports.isConnectedAgent(directory, id))) return { kind: "invalid" };
      return { kind: "consent", proposal: { kind: "gather", id: requestId, actorId, initialIds: ids } };
    }
    case "invite": {
      const ids = command.command.action.agentIds;
      if (!ids.length || !ids.every((id) => ports.isConnectedAgent(directory, id))) return { kind: "invalid" };
      return { kind: "consent", proposal: { kind: "invite", id: requestId, actorId, agentIds: ids } };
    }
    case "ask":
      return {
        kind: "consent",
        proposal: { kind: "ask", id: requestId, actorId, text: command.command.props.initialMessage },
      };
    case "direct": {
      const { recipientId, text } = command.command.reply;
      const route = ports.resolveRecipient(directory, actorId, recipientId);
      if (!route.ok || route.recipient.kind !== "agent" || !ports.isConnectedAgent(directory, route.recipient.id)) {
        return { kind: "invalid" };
      }
      return {
        kind: "consent",
        proposal: { kind: "direct", id: requestId, actorId, recipientId: route.recipient.id, text },
      };
    }
  }
}

export function parseMeetingTurnReply(
  raw: string,
  directory: Directory,
  actorId: string,
  participants: readonly { id: string; name: string }[],
  mode: Mode,
  ports: ChatPorts,
): MeetingReplyResult {
  const command = parseMeetingCommand(raw, directory, actorId, ports.leaders(directory.members));
  if (!command.ok) return { ok: false };
  if (command.command.kind === "text") {
    return { ok: true, reply: command.command.text };
  }
  if (command.command.kind === "direct") {
    const { recipientId, text } = command.command.reply;
    const route = ports.resolveRecipient(directory, actorId, recipientId);
    const inMeeting = participants.some((p) => p.id === recipientId);
    if (mode === "chat" && inMeeting && route.ok && ports.isConnectedAgent(directory, route.recipient.id)) {
      return { ok: true, reply: { text, recipientId: route.recipient.id } };
    }
    return { ok: true, reply: text };
  }
  return { ok: false };
}

/** What the chat shows for a parsed action: plain text, the refusal, or text asking for the captain's consent. */
export function chatAnswer(
  parsed: ChatActionResult,
  words: { invalidAction: string; consentPending: string },
): { text: string; consent?: PendingConsent } {
  if (parsed.kind === "text") return { text: parsed.text };
  if (parsed.kind === "invalid") return { text: words.invalidAction };
  return { text: words.consentPending, consent: parsed.proposal };
}
