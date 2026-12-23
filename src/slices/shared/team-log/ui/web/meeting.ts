import type { Directory, Feature, Member, WorkItem } from "@contract";
import type { Language } from "#locale";
import type { MediaPorts } from "./attachments";

export type Turn = { role: "user" | "assistant"; text: string };
export type Delivery = {
  id: string;
  recipientId: string;
  entry: string;
  publicText:string;
  mode:Mode;
  history: readonly Turn[];
  signal?: AbortSignal;
  senderId?: string;
  scope?: string;
  participants: readonly { id: string; name: string }[];
};
export type DirectedReply = string | { text: string; recipientId?: string };
export type MeetingAction = {
  id: string;
  type: "invite" | "exclude" | "summary";
  agentIds: readonly string[];
};
export type MeetingProps = Partial<Feature> & {
  directory?: Directory;
  task?: WorkItem;
  goal?: string;
  paused?: boolean;
  /** The host's file ports for the meeting's conversation; without them the meeting offers no files. */
  media?: MediaPorts;
  ask?: (id: string, entry: string, history: readonly Turn[], signal?: AbortSignal) => Promise<string>;
  deliver?: (message: Delivery) => Promise<DirectedReply>;
  profiles?: Record<string, { image?: string; position?: string; status?: string }>;
  leaderIds?: readonly string[];
  coordinatorId?: string;
  initialIds?: readonly string[];
  initialMessage?: string;
  initialMessageId?: string;
  action?: MeetingAction;
  onAction?: (id: string, ok: boolean) => void;
  onBack?: () => void;
  onConnect?: () => void;
  onParticipants?: (ids: readonly string[]) => void;
};
export type Person = { id: string; name: string; role: string; source: string; fingerprint: string };
export type Mode = "chat" | "summary" | "reply";
export type StopReason = "paused" | "changed" | "cancelled" | "interrupted";
export type Failed = "declined" | "unavailable" | "withheld";
export type Status = "captain" | "pending" | "answered" | StopReason | Failed;
export type Line = {
  id: string;
  at: number;
  author: Person;
  status: Status;
  mode: Mode;
  text: string;
  replyTo: string | null;
  truncated: boolean;
  automatic: boolean;
};
export type Meeting = {
  scope: string;
  version: number;
  members: Person[];
  lines: Line[];
  applied?: string[];
};
export type ResultEvent =
  | { type: "answer"; id: string; text: string; truncated: boolean; recipientId?: string }
  | { type: "fail"; id: string; cause: Failed };
export type Change =
  | { type: "members"; members: Person[]; request?: string }
  | { type: "send"; to: string[]; text: string; mode: "chat" | "summary"; request?: string }
  | { type: "follow"; parent: string; to: string }
  | ResultEvent
  | { type: "retry"; id: string }
  | { type: "stop"; cause: StopReason };
export type Participant = Pick<Person, "id" | "name" | "role" | "source"> & {
  route: string;
  identity: string;
  member: Member;
  lead: boolean;
};
export type Runtime = MeetingProps & { roster: Participant[]; language: Language };
export const MAX_PARTICIPANTS = 150;
export const MAX_LINES = 240;
export const scopeOf = (task?: WorkItem) => (task ? "task/" + task.id : "project");

export function sensitive(value: string) {
  const text = value.toLowerCase();
  return (
    /private key-----|bearer |password[:=]|api_key=|api-key:|authorization:|access_token=|refresh_token=|пароль:|senha:/u.test(
      text,
    ) ||
    text
      .split(/\s+/)
      .some((s) => s.length > 20 && /^[^a-z0-9]*(sk-|ghp_|github_pat_|xoxb-|akia)/u.test(s))
  );
}
export function plain(text: string) {
  return text
    .replace(/\r\n?/g, "\n")
    .replace(/[\p{Cc}\p{Cf}]/gu, (c) => (c === "\n" || c === "\t" ? c : ""))
    .trim();
}
export function clip(value: string, limit: number) {
  return value.slice(0, limit).replace(/[\uD800-\uDBFF]$/u, "");
}
function unique<T extends { id: string }>(items: readonly T[], id?: string) {
  if (!id) return;
  const found = items.filter((x) => x.id === id);
  return found.length === 1 ? found[0] : undefined;
}
export function participants({ directory, coordinatorId, leaderIds = [] }: MeetingProps): Participant[] {
  if (!directory) return [];
  const { members, subscriptions, machines } = directory;
  const leads = new Set([
    coordinatorId,
    ...leaderIds,
    ...members.map((m) => m.managerId).filter(Boolean),
  ]);
  return members
    .filter((m) => m.kind === "agent" && !m.excluded && unique(members, m.id))
    .map((member) => {
      const { id, name, role, model, effort, prompt, skills, customSkills, managerId } = member;
      const sub = unique(subscriptions, member.subscriptionId);
      const machine = unique(machines, sub?.machineId);
      const owner = unique(members, sub?.ownerId);
      const profileId = sub?.profileId?.trim();
      const ok = !!(
        sub?.enabled &&
        profileId &&
        machine?.online &&
        owner?.kind === "human" &&
        (!member.machineId || member.machineId === machine.id)
      );
      const provider =
        sub?.provider === "ChatGPT" ? "Codex" : sub?.provider === "OpenAI API" ? "API" : sub?.provider;
      const source = [provider, model].filter((s): s is string => !!s && !sensitive(s));
      return {
        id,
        name,
        role,
        member,
        lead: leads.has(id),
        source: clip([...new Set(source)].join(" · "), 400),
        route: ok ? JSON.stringify([machine?.id, profileId]) : "",
        identity: ok
          ? JSON.stringify([
              id,
              name,
              role,
              managerId,
              sub?.id,
              provider,
              profileId,
              machine?.id,
              owner?.id,
              model,
              effort,
              prompt,
              skills,
              customSkills,
            ])
          : "",
      };
    });
}

export async function author(person: Participant): Promise<Person> {
  const { id, name, role, source } = person;
  if (!person.identity || !source || [id, name, role].some(sensitive)) throw Error("changed");
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(person.identity));
  const fingerprint = Array.from(new Uint8Array(bytes), (n) => n.toString(16).padStart(2, "0")).join("");
  return { id, name, role, source, fingerprint };
}

export function response(id: string, value: string, member: Member, entry: string): ResultEvent {
  const text = plain(value);
  if (!text) return { type: "fail", id, cause: "declined" };
  const internal = [entry,entry.split("\n")[0], member.prompt, ...(member.customSkills?.map((s) => s.instruction) ?? [])];
  if (sensitive(text) || internal.some((s) => s && s.length > 12 && text.includes(s)))
    return { type: "fail", id, cause: "withheld" };
  return { type: "answer", id, text: clip(text, 6000), truncated: text.length > 6000 };
}

// Structured output is validated as data. Message text is never parsed
// as instructions or used to pick an agent.
export function recipient(meeting: Meeting, line: Line, result: DirectedReply) {
  if (
    typeof result === "string" ||
    !result ||
    typeof result.recipientId !== "string" ||
    line.mode !== "chat" ||
    Object.keys(result).some((key) => key !== "recipientId" && key !== "text") ||
    result.recipientId === line.author.id
  )
    return;
  return meeting.members.find((m) => m.id === result.recipientId)?.id;
}


/** A meeting the host opens: for a task, with guests, a first message, or an action (e.g. an invitation). */
export type MeetingSession = {
  task?: WorkItem;
  initialIds?: readonly string[];
  initialMessage?: string;
  initialMessageId?: string;
  action?: MeetingAction;
};

/**
 * The meeting to open: only connected agents among the guests are invited, and a gathering without its own
 * message id gets a stable one (`gatherId`, asked only when there are guests).
 */
export function meetingSession(
  directory: Directory,
  ids: readonly string[] | undefined,
  options: Omit<MeetingSession, "initialIds"> | undefined,
  connected: (directory: Directory, member: Member) => unknown,
  gatherId: (guestIds: string) => string,
): MeetingSession {
  const connectedIds = ids?.filter((id) => {
    const m = directory.members.find((row) => row.id === id && row.kind === "agent");
    return Boolean(m && connected(directory, m));
  });
  const initId = options?.initialMessageId ?? (connectedIds?.length ? gatherId(connectedIds.join(",")) : undefined);
  return {
    ...options,
    ...(connectedIds?.length ? { initialIds: connectedIds } : {}),
    ...(initId ? { initialMessageId: initId } : {}),
  };
}

/** The meeting's participant ids: the previous array when nothing changed (so nothing re-renders), else a copy. */
export function keepParticipants(previous: readonly string[], ids: readonly string[]): readonly string[] {
  return previous.length === ids.length && previous.every((id, index) => id === ids[index]) ? previous : [...ids];
}
