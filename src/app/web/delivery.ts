import { useEffect, type ReactNode } from "react";
import type { Directory, Receipt } from "@contract";
import { useCopy } from "#locale";
import { activeAccount, agentContext } from "../../slices/shared/crew/ui/web";
import { loadGroup, sanitizePublicHistory, sendGroup, useInboxDelivery, type GroupDraft, type HistoryEntry, freshFor, publicLine, unreadOf, useInboxSummary } from "../../slices/shared/inbox/ui/web";
import { meetingToolPrompt } from "../../slices/shared/team-log/ui/web";
import { words } from "./words";
import { dialogTo, filesIn } from "./messenger";
import { fileLink, listFiles, mediaDelivery, mediaUrl, removeMedia, takeFile, uploadMedia, MAX_MEDIA_BYTES } from "../../slices/shared/message-media/ui/web";
import type { Project } from "./project";
import { useServices, type ServiceRoute } from "./services";

export { sanitizePublicHistory, type HistoryEntry };

type DeliveryOptions = Parameters<typeof useInboxDelivery>[0];
type Params = Omit<DeliveryOptions, "ports"> & Pick<DeliveryOptions["ports"], "parseMeetingTurnReply">;

/** The groups the summary names and the list read earlier lacks: they were made after it. */
export const unlistedGroups = (unreadBy: Readonly<Record<string, number>> = {}, list?: Readonly<Record<string, unknown>>) =>
  list ? Object.keys(unreadBy).filter((key) => key.startsWith("group:") && !(key.slice("group:".length) in list)).join() : "";

/** The inbox delivery of inbox, fed with the crew, skills and meeting rules and the wording of this host. */
export function useHostInbox({ parseMeetingTurnReply, ...params }: Params & { directory: Directory }) {
  const t = useCopy(words);
  const messages = { paused: t.paused, cancelled: t.cancelled, failed: t.failed, unavailable: t.unavailable, noAccess: t.noAccess };
  return useInboxDelivery({
    ...params,
    ports: {
      activeAccount,
      agentContext,
      meetingToolPrompt,
      parseMeetingTurnReply,
      messages,
    },
  });
}

const ownMedia = { upload: uploadMedia, remove: removeMedia, url: mediaUrl, delivery: mediaDelivery, link: fileLink, maxBytes: MAX_MEDIA_BYTES };
// The files of the project are the captain's to take.
const media = { ...ownMedia, files: listFiles, take: takeFile };
export const memberMedia: typeof ownMedia & Partial<Pick<typeof media, "files" | "take">> = ownMedia;

type Log = Array<{ who: "me" | "mira"; body: string }>;
type Thread = Readonly<{ kind: "direct" | "group"; id: string }>;
type GroupLines = Parameters<typeof sendGroup>[2];

/**
 * READ + U3, the other half of the host's inbox: one summary of unread lines per user for the Bridge, the worldless
 * tabs and the Communications centre; a reply through the chat refreshes it; WorkChat's host props (the officer's
 * lines go to the officer, files in every direct dialog, an opened direct dialog is the chosen contact; the user's
 * groups, the open one first, their lines through the inbox slice's client and no files in them; the buttons of
 * Telegram and Slack, and the panel of the service the address opens, which WorkChat shows in place of the
 * conversation until To conversations).
 */
export function useCommsHost(p: {
  canLink: boolean;
  server?: { session: { user?: Pick<NonNullable<Project["session"]["user"]>, "id"> | null } };
  mira?: { id: string };
  /** The conversation the address names in the centre. The picked contact (`selectedId`) is it, while it is a contact,
   *  else the officer, else the first contact; only the named thread is `selected`. */
  workId?: string;
  bridgeContacts: Readonly<Record<string, { person?: { id: string } }>>;
  /** The centre's groups (useCentreGroups). */
  /** The host's pause. Without the captain's link the direct dialogs are paused as well; the groups are not, since the
   *  server checks each member's rights there (`groupPaused`). */
  paused: boolean;
  connect: ServiceRoute;
  groups: { create?: (draft: GroupDraft) => Promise<string>; list?: Readonly<Record<string, Readonly<{ name: string; members: readonly string[] }>>>; id?: string; open: (id: string | undefined) => void; reread?: () => void };
  selectWorkId: (id: string | undefined) => void;
  closeMeeting: () => void;
  sendChat: (id: string, text: string, log: Log, told?: (receipt: Receipt) => void) => Promise<string>;
  officerReply?: (text: string, told?: (receipt: Receipt) => void) => Promise<string>;
  officerRevision?: string;
  actions?: ReactNode;
  /** An agent's stored answer as the talk shows it, without what was meant for the app. */
  readLine: (agentId: string, text: string) => string;
  /** Tells of every letter taken or answered: the summary, with who is writing, is asked again then. */
  inbox?: { subscribe: (listener: () => void) => () => void } | null;
}) {
  const userId = p.server?.session.user?.id;
  const officerId = p.mira?.id;
  const contacts = p.bridgeContacts;
  const workContact = p.workId && contacts[p.workId] ? p.workId
    : officerId && contacts[officerId] ? officerId : Object.keys(contacts)[0];
  const open = p.groups.id;
  // A member writes to their own agents and to no other: without that there is no message field, on the
  // bridge and in the centre alike. The server holds the same rule.
  const own = (id?: string) => !!userId && !!id && contacts[id]?.person?.id === userId;
  const closedTo = (id?: string) => !!p.server && !p.canLink && !own(id);
  const paused = p.paused || (!p.canLink && !own(workContact));
  const services = useServices(p.paused || !p.canLink, p.connect);
  // Never the auto-picked contact: a narrow screen opens a conversation only when the address names it.
  const selected: Thread | undefined = open ? { kind: "group", id: open } : p.workId ? { kind: "direct", id: p.workId } : undefined;
  const { summary, refresh, read } = useInboxSummary(!!p.server?.session.user, userId, (agentId, body) =>
    publicLine(body, agentId, p.readLine),
  );
  useEffect(() => p.inbox?.subscribe(refresh), [p.inbox, refresh]);
  // Such a group has no row to carry its number until the list is read again.
  const unlisted = unlistedGroups(summary?.unreadBy, p.groups.list);
  useEffect(() => {
    if (unlisted) p.groups.reread?.();
  }, [unlisted, p.groups.reread]);
  // The tab counts what a person can find: what is no longer in the lists has no row to carry a mark.
  const rows = [...Object.keys(contacts), ...Object.keys(p.groups.list ?? {}).map((id) => "group:" + id)];
  const unread = summary && unreadOf(summary, rows);
  const withRefresh = (run: Promise<string>) => {
    run.then(refresh, refresh);
    return run;
  };
  const reply: typeof p.sendChat = (id, text, log, told) => withRefresh(p.sendChat(id, text, log, told));
  const officer = p.officerReply;
  const officerReply: typeof officer = officer && ((text, told) => withRefresh(officer(text, told)));
  const workChat = {
    revision: !open && workContact === officerId ? p.officerRevision : undefined,
    unread: summary?.unreadBy,
    onReadConversation: read,
    fresh: freshFor(summary, workContact),
    writing: summary?.writing,
    filesIn,
    media: userId ? (p.canLink ? media : memberMedia) : undefined,
    onDialog: dialogTo(p.selectWorkId, p.groups.open),
    onSelect: (id: string) => {
      p.closeMeeting();
      p.selectWorkId(id);
    },
    groups: p.groups.list,
    onCreateGroup: p.groups.create,
    selectedId: workContact,
    selected,
    onSelectThread: (key: Thread) => {
      p.closeMeeting();
      p.connect.open(undefined);
      if (key.kind === "direct") p.selectWorkId(key.id);
      p.groups.open(key.kind === "group" ? key.id : undefined);
    },
    loadGroup: (id: string, after?: string) => loadGroup(id, { after }),
    onSendGroup: (id: string, text: string, history: GroupLines, clientId: string) => sendGroup(id, text, history, clientId),
    onSend: (id: string, text: string, log: Log, told?: (receipt: Receipt) => void) =>
      id === officerId && officerReply ? officerReply(text, told) : reply(id, text, log, told),
    actions: workContact === officerId ? p.actions : undefined,
    paused,
    groupPaused: p.paused,
    closed: closedTo(workContact),
    connectors: services.connectors,
    servicePanel: services.panel,
    // To conversations: the address goes back to the conversation under the panel (one step back in history).
    onServiceBack: () => p.connect.open(undefined),
  };
  const bridge = { inboxSummary: summary && { ...summary, unread: unread ?? 0 }, onReadConversation: read, closedTo };
  return { key: userId ?? "local", unread, plan: summary?.plan, why: summary?.why, reply, officerReply, bridge, workChat };
}
