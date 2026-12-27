import type { Directory, Member } from "@contract";
import { commandOf } from "#api";
import { parseMeetingCommand } from "./meetingCommand";
import { plain, type DirectedReply, type Mode } from "./meeting";

/** What a letter is, from the action its sender chose and never from its words (F72): a decision goes up the
    route the inbox knows, a clarification to the member named. The same shape as the inbox's own. */
export type RouteIntent = { kind: "decision" } | { kind: "clarification"; to: string };

/** The inbox's refusals the chat explains in words; any other refusal is the plain `invalidAction`. */
export type RouteRefusal = "no_route" | "no_intent" | "recipient_gone";
const REFUSALS: ReadonlySet<string> = new Set<RouteRefusal>(["no_route", "no_intent", "recipient_gone"]);
const isRefusal = (reason?: string): reason is RouteRefusal => reason !== undefined && REFUSALS.has(reason);

/** Who a letter of this intent reaches, as the inbox's `resolveRecipient` answers. */
export type ResolveRecipient = (
  directory: Directory,
  senderId: string,
  intent?: RouteIntent,
) => { ok: true; recipient: Member; mode?: string } | { ok: false; reason?: string };

/** What the chat rules need from other slices; the host supplies it (crew, inbox, schedules). */
export type ChatPorts = {
  leaders: (directory: Directory) => readonly string[];
  isConnectedAgent: (directory: Directory, id: string) => boolean;
  resolveRecipient: ResolveRecipient;
  parseSchedule: (raw: string) =>
    | { matched: false }
    | { matched: true; ok: false }
    | { matched: true; ok: true; order: string; minutes?: number; at?: string; timeZone?: string; once?: true; for?: string };
};

export type ScheduleProposal = {
  kind: "schedule";
  id: string;
  actorId: string;
  /** The colleague the schedule is for; absent when it is the actor's own. */
  targetId?: string;
  userInstruction: string;
  order: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
  once?: true;
};

export type PendingConsent =
  | ScheduleProposal
  | { kind: "gather"; id: string; actorId: string; initialIds: readonly string[] }
  | { kind: "invite"; id: string; actorId: string; agentIds: readonly string[] }
  | { kind: "ask"; id: string; actorId: string; text: string }
  | {
      kind: "direct";
      id: string;
      actorId: string;
      /** The recipient the captain was shown. */
      recipientId: string;
      text: string;
      /** What the letter is, as stored: `{kind:"decision"}` for a question for a decision; absent on a
          clarification and on proposals stored before it. Read with `storedIntent`, which refuses any other shape. */
      intent?: unknown;
      /** The inbox's route mode when the recipient was shown (`manager`, `first-officer`). */
      route?: string;
    };

export type ChatActionResult =
  | { kind: "text"; text: string }
  | { kind: "consent"; proposal: PendingConsent }
  /** A question for a decision whose route ends at a person: it stays in the chat as text addressed to them. */
  | { kind: "to_person"; recipientId: string; name: string; text: string }
  | { kind: "refused"; reason: RouteRefusal }
  | { kind: "invalid" };

export type MeetingReplyResult = { ok: true; reply: DirectedReply } | { ok: false };

/** The words and the command of an answer; one that ends with no command is read whole, as it came. */
const split = (raw: string) => commandOf(plain(raw)) ?? { words: "", command: raw };

/** An action of the chat; the words the agent said before it stay with it. */
export function parseChatAction(
  raw: string,
  directory: Directory,
  actorId: string,
  userInstruction: string,
  requestId: string,
  ports: ChatPorts,
): ChatActionResult & { words?: string } {
  const { words, command } = split(raw);
  const parsed = readChatAction(command, directory, actorId, userInstruction, requestId, ports);
  return words ? { ...parsed, words } : parsed;
}

function readChatAction(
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
    const whom = schedule.for?.replace(/^@/, "").toLowerCase();
    const target = whom ? directory.members.find((m) => m.id.toLowerCase() === whom || m.name.toLowerCase() === whom) : undefined;
    if (whom && !target) return { kind: "invalid" };
    return {
      kind: "consent",
      proposal: {
        kind: "schedule",
        id: requestId,
        actorId,
        ...(target && { targetId: target.id }),
        userInstruction: plain(userInstruction),
        order: schedule.order,
        minutes: schedule.minutes,
        at: schedule.at,
        timeZone: schedule.timeZone,
        once: schedule.once,
      },
    };
  }

  const command = parseMeetingCommand(raw, directory, actorId, ports.leaders(directory));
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
      const route = ports.resolveRecipient(directory, actorId, { kind: "clarification", to: recipientId });
      if (!route.ok || route.recipient.kind !== "agent" || !ports.isConnectedAgent(directory, route.recipient.id)) {
        return { kind: "invalid" };
      }
      return {
        kind: "consent",
        proposal: { kind: "direct", id: requestId, actorId, recipientId: route.recipient.id, text },
      };
    }
    case "decision": {
      const { text } = command.command;
      const route = ports.resolveRecipient(directory, actorId, { kind: "decision" });
      if (!route.ok) return isRefusal(route.reason) ? { kind: "refused", reason: route.reason } : { kind: "invalid" };
      const { recipient } = route;
      if (recipient.kind === "human") return { kind: "to_person", recipientId: recipient.id, name: recipient.name, text };
      if (!ports.isConnectedAgent(directory, recipient.id)) return { kind: "invalid" };
      const shown = { kind: "direct", id: requestId, actorId, recipientId: recipient.id, text, intent: { kind: "decision" } } satisfies PendingConsent;
      return { kind: "consent", proposal: route.mode ? { ...shown, route: route.mode } : shown };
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
  const said = split(raw);
  const command = parseMeetingCommand(said.command, directory, actorId, ports.leaders(directory));
  if (!command.ok) return { ok: false };
  const whole = (text: string) => [said.words, text].filter(Boolean).join("\n\n");
  const read = (text: string) => ({ ok: true as const, reply: whole(text) });
  if (command.command.kind === "text") {
    return read(command.command.text);
  }
  if (command.command.kind === "direct" || command.command.kind === "decision") {
    const { text } = command.command.kind === "direct" ? command.command.reply : command.command;
    const intent: RouteIntent =
      command.command.kind === "direct" ? { kind: "clarification", to: command.command.reply.recipientId } : { kind: "decision" };
    const route = ports.resolveRecipient(directory, actorId, intent);
    const recipientId = route.ok ? route.recipient.id : undefined;
    const inMeeting = participants.some((p) => p.id === recipientId);
    if (mode === "chat" && inMeeting && recipientId && ports.isConnectedAgent(directory, recipientId)) {
      return { ok: true, reply: { text: whole(text), recipientId } };
    }
    return read(text);
  }
  return { ok: false };
}

/** The words `chatAnswer` uses; the refusals and the question for a person fall back when a host has older words. */
export type AnswerWords = {
  invalidAction: string;
  consentPending: string;
  noRoute?: string;
  noIntent?: string;
  recipientGone?: string;
  /** The heading of a question for a decision that stays for a person; `{name}` is their name. */
  decisionFor?: string;
};

/** What the chat shows for a parsed action: plain text, a question for a person, the refusal, or text asking for
    the captain's consent. A question for a person is only text: no consent and nothing delivered to an agent. */
export function chatAnswer(parsed: ChatActionResult & { words?: string }, words: AnswerWords): { text: string; consent?: PendingConsent } {
  const answer = answerTo(parsed, words);
  return parsed.words ? { ...answer, text: `${parsed.words}\n\n${answer.text}` } : answer;
}

/** A stored answer as the talk shows it, read as the live one was. A proposal is not raised again from a line, and
    whom it named may have left since: only its words stay when it has any. */
export function storedAnswer(
  raw: string,
  words: AnswerWords,
  silent: string,
  read: (raw: string) => ChatActionResult & { words?: string },
): string {
  if (!commandOf(plain(raw))) return raw;
  const parsed = read(raw);
  if (parsed.kind === "consent") return parsed.words || silent;
  return parsed.words && (parsed.kind === "invalid" || parsed.kind === "refused") ? parsed.words : chatAnswer(parsed, words).text;
}

function answerTo(parsed: ChatActionResult, words: AnswerWords): { text: string; consent?: PendingConsent } {
  switch (parsed.kind) {
    case "text":
      return { text: parsed.text };
    case "invalid":
      return { text: words.invalidAction };
    case "refused": {
      const said = { no_route: words.noRoute, no_intent: words.noIntent, recipient_gone: words.recipientGone }[parsed.reason];
      return { text: said ?? words.invalidAction };
    }
    case "to_person": {
      const heading = words.decisionFor ? words.decisionFor.replace("{name}", parsed.name) : parsed.name;
      return { text: heading + "\n\n" + parsed.text };
    }
    case "consent":
      return { text: words.consentPending, consent: parsed.proposal };
  }
}
