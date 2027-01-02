import { useEffect, useMemo, type ReactNode } from "react";
import type { Sent } from "@contract";
import { loadGroup, sendGroup, type GroupDraft, freshFor, previewOf, unreadOf, useInboxSummary } from "../../slices/shared/inbox/ui/web";
import { dialogTo, filesIn } from "./messenger";
import { fileLink, listFiles, mediaUrl, removeMedia, takeFile, uploadMedia } from "../../slices/shared/message-media/ui/web";
import type { Project } from "./project";
import { useServices, type ServiceRoute } from "./services";

/** The groups the summary names and the list read earlier lacks: they were made after it. */
export const unlistedGroups = (unreadBy: Readonly<Record<string, number>> = {}, list?: Readonly<Record<string, unknown>>) =>
  list ? Object.keys(unreadBy).filter((key) => key.startsWith("group:") && !(key.slice("group:".length) in list)).join() : "";

const ownMedia = { upload: uploadMedia, remove: removeMedia, url: mediaUrl, link: fileLink };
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
  bridgeContacts: Readonly<Record<string, unknown>>;
  /** The host's pause. Without the captain's link the direct dialogs are paused as well; the groups are not, since the
   *  server checks each member's rights there (`groupPaused`). */
  paused: boolean;
  connect: ServiceRoute;
  /** The centre's groups (useCentreGroups). */
  groups: { create?: (draft: GroupDraft) => Promise<string>; list?: Readonly<Record<string, Readonly<{ name: string; members: readonly string[] }>>>; id?: string; open: (id: string | undefined) => void; reread?: () => void };
  selectWorkId: (id: string | undefined) => void;
  sendChat: (id: string, text: string, log: Log) => Promise<Sent>;
  actions?: ReactNode;
}) {
  const userId = p.server?.session.user?.id;
  const officerId = p.mira?.id;
  const contacts = p.bridgeContacts;
  const workContact = p.workId && contacts[p.workId] ? p.workId
    : officerId && contacts[officerId] ? officerId : Object.keys(contacts)[0];
  const open = p.groups.id;
  // Whom a member may write to the server says, in the summary: to any other agent there is no message field, on
  // the bridge and in the centre alike.
  const { summary, refresh, read } = useInboxSummary(!!p.server?.session.user, userId);
  const atWork = useMemo(() => new Map(summary?.atWork?.map((id) => [id, summary.doing?.[id]])), [summary?.atWork, summary?.doing]);
  const member = !!p.server && !p.canLink;
  const reached = (id?: string) => !!id && !!summary?.reach?.some((agent) => agent.id === id);
  const closedTo = (id?: string) => member && !reached(id);
  const paused = p.paused || (!p.canLink && !reached(workContact));
  const services = useServices(p.paused || !p.canLink, p.connect);
  // Never the auto-picked contact: a narrow screen opens a conversation only when the address names it.
  const selected: Thread | undefined = open ? { kind: "group", id: open } : p.workId ? { kind: "direct", id: p.workId } : undefined;
  // Such a group has no row to carry its number until the list is read again.
  const unlisted = unlistedGroups(summary?.unreadBy, p.groups.list);
  useEffect(() => {
    if (unlisted) p.groups.reread?.();
  }, [unlisted, p.groups.reread]);
  // The tab counts what a person can find: what is no longer in the lists has no row to carry a mark.
  const rows = [...Object.keys(contacts), ...Object.keys(p.groups.list ?? {}).map((id) => "group:" + id)];
  const unread = summary && unreadOf(summary, rows);
  const reply: typeof p.sendChat = (id, text, log) => {
    const run = p.sendChat(id, text, log);
    run.then(refresh, refresh);
    return run;
  };
  const workChat = {
    unread: summary?.unreadBy,
    onReadConversation: read,
    fresh: freshFor(summary, open ? "group:" + open : workContact),
    writing: summary?.writing,
    mine: summary?.mine,
    filesIn,
    media: userId ? (p.canLink ? media : memberMedia) : undefined,
    onDialog: dialogTo(p.selectWorkId, p.groups.open),
    groups: p.groups.list,
    onCreateGroup: p.groups.create,
    selectedId: workContact,
    selected,
    onSelectThread: (key: Thread) => {
      p.connect.open(undefined);
      if (key.kind === "direct") p.selectWorkId(key.id);
      p.groups.open(key.kind === "group" ? key.id : undefined);
    },
    loadGroup: (id: string) => loadGroup(id, userId),
    onSendGroup: (id: string, text: string, history: GroupLines, clientId: string) => sendGroup(id, text, history, clientId),
    onSend: reply,
    actions: workContact === officerId ? p.actions : undefined,
    paused,
    groupPaused: p.paused,
    closed: closedTo(workContact),
    connectors: services.connectors,
    servicePanel: services.panel,
    // To conversations: the address goes back to the conversation under the panel (one step back in history).
    onServiceBack: () => p.connect.open(undefined),
  };
  const bridge = { inboxSummary: summary && { unread: unread ?? 0, latest: previewOf(summary) }, onReadConversation: read, closedTo, fresh: (id: string) => freshFor(summary, id), writing: summary?.writing, mine: summary?.mine };
  return { key: userId ?? "local", unread, latest: summary?.latest, why: summary?.why, atWork, reply, bridge, workChat };
}
