import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { Button } from "#controls";
import { useCopy } from "#locale";
import type { GroupMessages, Receipt } from "@contract";
import {
  afterService,
  ChatStore,
  keyOf,
  nextPane,
  routedPane,
  shownPane,
  type Contact,
  type Group,
  type Messages,
  type PaneEvent,
  type PaneState,
  type ThreadKey,
} from "./workChatState";
import type { Connector } from "./Connectors";
import type { MediaPorts } from "./attachments";
import { ReadMarks } from "./readMarks";
import { DeliveryNotes } from "./deliveryNotes";
import { focusShown } from "./paneFocus";
import { hostPorts } from "./workChatPorts";
import { ContactList, type CreateGroup } from "./WorkChatList";
import { Dialog } from "./WorkChatDialog";
import { workChatCopy } from "./workChatCopy";
import s from "./workChat.module.css";

export type WorkChatProps = {
  contacts: Readonly<Record<string, Contact>>;
  selectedId?: string;
  onSelect: (id: string) => void;
  /** Writing is closed: in direct dialogs, and in groups too unless `groupPaused` says otherwise. */
  paused: boolean;
  /** Writing in department groups is closed. Not given, it is `paused` (an older host). Who may write in a
      group the server decides (403 not_member); the chat does not guess it. */
  groupPaused?: boolean;
  onTerminal: (id: string) => void;
  onProfile: (id: string) => void;
  /** F76: remove the agent of the open chat from the crew, as its card does. */
  onExclude?: (id: string) => void;
  onMeeting: (ids: string[]) => void;
  onConnect: () => void;
  loadConversation: (id: string) => Promise<Messages>;
  /** `told` takes what becomes of this letter; without a call the line has no mark. */
  onSend: (id: string, text: string, history: Messages, told?: (r: Receipt) => void) => Promise<string>;
  actions?: ReactNode;
  meeting?: ReactNode;
  /** Why a letter to this agent waits, in the host's words; nothing when it has nothing to say. */
  waitNote?: (agentId: string) => string | undefined;
  /** Delivery 2: department groups of this user, by department id, with members from the server. */
  groups?: Readonly<Record<string, Group>>;
  onCreateGroup?: CreateGroup;
  /** The dialog the address names (`#/chat/<id>`, or a group); none for `#/chat`. When given it wins over
      `selectedId`, and a narrow window shows its conversation. `selectedId` is the general pick, the host's
      own first agent for the wide list included: it never switches a narrow window to a conversation. */
  selected?: ThreadKey;
  /** Delivery 2: called on any pick instead of `onSelect`. */
  onSelectThread?: (key: ThreadKey) => void;
  loadGroup?: (id: string, after?: string) => Promise<GroupMessages>;
  onSendGroup?: (id: string, text: string, history: GroupMessages, clientId: string) => Promise<GroupMessages>;
  /** A messaging service's own panel (setting it up, its state), shown inside the chat in the
      conversation's place, with a way back on top. The open conversation and its draft stay. */
  servicePanel?: ReactNode;
  /** "Back to chats" on the service's panel: the host closes it. */
  onServiceBack?: () => void;
  /** Working messaging services (Telegram, Slack) from their slices; none, no buttons. */
  connectors?: readonly Connector[];
  /** Files (message-media): without them the chat offers no attachments. */
  media?: MediaPorts;
  /** Where files may go, when not every direct dialog takes them (a reply path outside inbox does not). */
  filesIn?: (key: ThreadKey) => boolean;
  /** The open dialog, for the address bar: a thread when one opens, undefined when Back closes it. */
  onDialog?: (key: ThreadKey | undefined) => void;
  /** READ: the open direct dialog was shown up to this letter id (only on screen, never backwards). */
  onReadConversation?: (agentId: string, throughId: string) => void;
  /** READ: the user's unread letters across Communications, from the host's one summary. */
  unread?: number;
  /** READ: the newest line id of the open direct dialog, from the host's one summary. A new id that is
      not shown yet loads the dialog once; ids are passed through unchanged. */
  fresh?: string;
  /** The agents at an answer to this user's own letter now. */
  writing?: readonly string[];
  /** The host keeps the chat mounted when hidden. Re-read on return or a change to this thread. */
  visible?: boolean;
  revision?: string;
};

/** The open thread, if it still exists among the contacts or the groups. */
export function current(p: Pick<WorkChatProps, "selected" | "selectedId" | "contacts" | "groups">) {
  const key = p.selected ?? (p.selectedId ? ({ kind: "direct", id: p.selectedId } as const) : undefined);
  if (!key) return undefined;
  return (key.kind === "direct" ? p.contacts[key.id] : p.groups?.[key.id]) ? key : undefined;
}

/** One store per mounted chat; it always calls the host's latest callbacks. */
function useChatStore(p: WorkChatProps) {
  const latest = useRef(p);
  useEffect(() => {
    latest.current = p;
  });
  const [store] = useState(() => new ChatStore(hostPorts(() => latest.current)));
  const [marks] = useState(() => new ReadMarks((agentId, through) => latest.current.onReadConversation?.(agentId, through)));
  const [notes] = useState(() => new DeliveryNotes((thread, id) => latest.current.media?.delivery?.(thread, id) ?? Promise.resolve(null)));
  useSyncExternalStore(store.subscribe, store.snapshot, store.snapshot);
  const open = current(p);
  const key = open && p.visible !== false && !p.meeting && !p.servicePanel ? keyOf(open) : undefined;
  useEffect(() => {
    store.open(key, p.revision);
  }, [key, p.revision, store]);
  // The open group asks every 2 seconds, while the page is visible; one request at a time.
  useEffect(() => {
    if (!key?.startsWith("group:")) return;
    let closed = false;
    let timer: ReturnType<typeof setTimeout>;
    const turn = async () => {
      if (document.visibilityState === "visible") await store.poll(key);
      if (!closed) timer = setTimeout(turn, 2000);
    };
    timer = setTimeout(turn, 2000);
    return () => {
      closed = true;
      clearTimeout(timer);
    };
  }, [key, store]);
  useEffect(() => {
    if (key?.startsWith("direct:")) store.fresh(key, p.fresh);
  }, [key, p.fresh, store]);
  return { store, open, marks, notes };
}

/** A service's panel in the conversation's place: the way back to the conversations on top, then the panel. */
export function ServicePanel({ label, panel, onBack }: { label: string; panel: ReactNode; onBack: () => void }) {
  return (
    <div className={s.meeting} data-focus="dialog" tabIndex={-1}>
      <Button variant="ghost" className={s.toChats} onClick={onBack}>
        {label}
      </Button>
      {panel}
    </div>
  );
}

type RightProps = {
  p: WorkChatProps;
  open?: ThreadKey;
  store: ChatStore;
  marks?: ReadMarks;
  notes?: DeliveryNotes;
  onBack: () => void;
  onMeeting: (ids: string[]) => void;
  onServiceBack: () => void;
};

/** The right side of the chat: a service's panel, the host's meeting, or the conversation. The store
    keeps every thread and draft, so whichever is shown, the conversation is the same when it returns. */
export function Right({ p, open, store, marks, notes, onBack, onMeeting, onServiceBack }: RightProps) {
  const t = useCopy(workChatCopy);
  if (p.servicePanel) return <ServicePanel label={t.toChats} panel={p.servicePanel} onBack={onServiceBack} />;
  if (p.meeting)
    return (
      <div className={s.meeting} data-focus="dialog" tabIndex={-1}>
        {p.meeting}
      </div>
    );
  return <Dialog {...p} open={open} store={store} marks={marks} notes={notes} onBack={onBack} onMeeting={onMeeting} />;
}

/** The work chat as a messenger: groups and agents on the left, the thread (or the host's meeting) on the right. */
export function WorkChat(p: WorkChatProps) {
  const t = useCopy(workChatCopy);
  const { store, open, marks, notes } = useChatStore(p);
  const route = p.selected && current({ ...p, selectedId: undefined });
  // A meeting the host opens is a screen of its own: it is shown when it appears, not only when picked here.
  const routed = p.meeting ? "meeting" : route ? keyOf(route) : "";
  const [state, setState] = useState<PaneState>(() => routedPane(undefined, routed));
  // The address changed (a reload, back or forward, a card): its screen, set while rendering.
  if (state.routed !== routed) setState(routedPane(state, routed));
  const service = Boolean(p.servicePanel);
  const pane = shownPane(state.pane, service);
  const [ticks, setTicks] = useState<string[]>([]);
  const root = useRef<HTMLElement>(null);
  const swapped = useRef(false);
  const previousService = useRef(service);
  useEffect(() => {
    if (!swapped.current && service === previousService.current) return;
    previousService.current = service;
    swapped.current = false;
    focusShown(root.current, pane);
  }, [pane, service]);
  const move = (event: PaneEvent) => {
    swapped.current = true;
    setState((v) => ({ ...v, pane: nextPane(v.pane, event) }));
  };
  const pick = (key: ThreadKey) => {
    if (p.onSelectThread) p.onSelectThread(key);
    else if (key.kind === "direct") p.onSelect(key.id);
    move("select");
    p.onDialog?.(key);
  };
  const meet = (ids: string[]) => {
    p.onMeeting(ids);
    move("meeting");
  };
  const back = () => {
    move("back");
    p.onDialog?.(undefined);
  };
  const serviceBack = () => {
    setState((v) => ({ ...v, pane: afterService(v.pane, Boolean(route)) }));
    p.onServiceBack?.();
  };
  return (
    <div className={s.frame}>
      <section ref={root} className={s.chat} data-pane={pane} aria-label={t.chat}>
        <ContactList
          contacts={p.contacts}
          groups={p.onSelectThread ? p.groups : undefined}
          open={open}
          ticks={ticks}
          onTicks={setTicks}
          onCreateGroup={p.onCreateGroup}
          onPick={pick}
          onMeeting={meet}
          onConnect={p.onConnect}
          connectors={p.connectors}
          unread={p.unread}
        />
        <div className={s.right}>
          <Right p={p} open={open} store={store} marks={marks} notes={notes} onBack={back} onMeeting={meet} onServiceBack={serviceBack} />
        </div>
      </section>
    </div>
  );
}
