import { Fragment, useEffect, useRef, useState, type DragEvent, type ReactNode, type RefObject } from "react";
import { mayMark, type ReadMarks } from "./readMarks";
import { answered, type DeliveryNotes } from "./deliveryNotes";
import { MessagesSquare, SendHorizontal, SquareTerminal, UserMinus } from "lucide-react";
import { Button, CutFrame, DayLabel, MemberSettingsIcon, MessageFoot, ReceiptMark, Typing, Portrait, Loading, Markdown, dayStarts } from "#controls";
import { useCopy } from "#locale";
import { LETTER_CODES, split, type MediaPorts } from "./attachments";
import { author, keyOf, type ChatStore, type Contact, type Group, type Line, type ThreadKey } from "./workChatState";
import { BackButton, Face } from "./WorkChatList";
import { Files, Tray, pasteLink } from "./WorkChatMedia";
import { VoiceReply } from "./VoiceReply";
import { micInstead } from "./voicePress";
import { Entry } from "./Entry";
import { useAtEnd } from "./atEnd";
import { workChatCopy } from "./workChatCopy";
import { mediaCopy } from "./mediaCopy";
import conversation from "./assets/conversation.svg?inline";
import s from "./workChat.module.css";

type DialogProps = {
  open?: ThreadKey;
  contacts: Readonly<Record<string, Contact>>;
  groups?: Readonly<Record<string, Group>>;
  store: ChatStore;
  marks?: ReadMarks;
  notes?: DeliveryNotes;
  paused: boolean;
  groupPaused?: boolean;
  closed?: boolean;
  actions?: ReactNode;
  unread?: Readonly<Record<string, number>>;
  onBack: () => void;
  onTerminal?: (id: string) => void;
  onProfile: (id: string) => void;
  /** F76: the card's own "remove from crew", with its dialog; without it (no right) there is no button. */
  onExclude?: (id: string) => void;
  media?: MediaPorts;
  writing?: readonly string[];
  waitNote?: (agentId: string) => string | undefined;
  /** The host's hidden chat keeps no recorder: the microphone is released. */
  visible?: boolean;
};

export function Dialog(p: DialogProps) {
  const t = useCopy(workChatCopy);
  const [dragging, drag] = useState(false);
  const input = useRef<HTMLTextAreaElement>(null);
  const contact = p.open?.kind === "direct" ? p.contacts[p.open.id] : undefined;
  const group = p.open?.kind === "group" ? p.groups?.[p.open.id] : undefined;
  if (!p.open || (!contact && !group)) {
    return (
      <div className={s.dialog} data-focus="dialog">
        <BackButton onBack={p.onBack} />
        <p className={s.placeholder}>{t.choose}</p>
      </div>
    );
  }
  const key = keyOf(p.open);
  const paused = group ? (p.groupPaused ?? p.paused) : p.paused;
  const mention = (name: string) => {
    const prefix = `@${name} `;
    const draft = p.store.thread(key).draft;
    if (!draft.startsWith(prefix)) p.store.draft(key, prefix + draft);
    input.current?.focus();
  };
  const whose = group ? { members: group.members } : { direct: p.open.id };
  // Dropped files only join the letter: it goes by Enter or the button, so the cursor is left in the field.
  const drop = (e: DragEvent) => {
    e.preventDefault();
    drag(false);
    if (!p.store.canAttach(key)) return;
    for (const file of Array.from(e.dataTransfer.files)) void p.store.attach(key, file);
    input.current?.focus();
  };
  return (
    <div className={s.dialog} data-focus="dialog" data-dragging={dragging || undefined}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        drag(p.store.canAttach(key));
      }}
      onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) drag(false); }}
      onDrop={drop}>
      {contact && <Head {...p} id={p.open.id} contact={contact} />}
      {group && <GroupHead {...p} group={group} mention={key === "group:crew" && !paused ? mention : undefined} />}
      <Feed id={key} store={p.store} whose={whose} contacts={p.contacts} media={p.media} marks={p.marks} notes={p.notes} waiting={contact && p.waitNote?.(p.open.id)} writing={contact && p.writing?.includes(p.open.id)} unread={contact ? (p.unread?.[p.open.id] ?? 0) : 0} />
      {(group || !p.closed) && <Composer input={input} id={key} store={p.store} paused={paused} actions={group ? undefined : p.actions} hidden={p.visible === false} />}
    </div>
  );
}

function GroupHead(p: DialogProps & { group: Group; mention?: (name: string) => void }) {
  const t = useCopy(workChatCopy);
  const names = p.group.members.map((m) => p.contacts[m]?.name ?? m);
  return (
    <header className={s.head} tabIndex={-1}>
      <BackButton onBack={p.onBack} />
      <Portrait name="" className={s.face}><MessagesSquare /></Portrait>
      <span className={s.who}>
        <strong>{p.group.name}</strong>
        {p.mention && names.length ? (
          <small className={s.mentions}>
            {t.members(names.length)}
            {names.map((name, i) => (
              <button type="button" key={p.group.members[i]} onClick={() => p.mention?.(name)}>@{name}</button>
            ))}
          </small>
        ) : (
          <small>{t.members(names.length) + (names.length ? ": " + names.join(", ") : "")}</small>
        )}
      </span>
    </header>
  );
}

type HeadProps = Pick<DialogProps, "onBack" | "onTerminal" | "onProfile" | "onExclude"> & { id: string; contact: Contact };

function Head(p: HeadProps) {
  const { id, contact, onTerminal, onProfile, onExclude } = p;
  const t = useCopy(workChatCopy);
  return (
    <header className={s.head} tabIndex={-1}>
      <BackButton onBack={p.onBack} />
      <Face contact={contact} />
      <span className={s.who}>
        <strong>{contact.name}</strong>
        <small>
          <span className={s.state} data-online={contact.online || undefined}>
            {contact.online ? t.online : t.offline}
          </span>
          {" · " + contact.role + " · " + t.subscription + ": " + contact.subscription}
        </small>
        {contact.task && <small>{t.task + ": " + contact.task}</small>}
      </span>
      <span className={s.tools}>
        {onTerminal && (
          <Button variant="ghost" className={s.icon} aria-label={t.terminal} title={t.terminal} onClick={() => onTerminal(id)}>
            <SquareTerminal aria-hidden />
          </Button>
        )}
        <Button variant="ghost" className={s.icon} aria-label={t.profile} title={t.profile} onClick={() => onProfile(id)}>
          <MemberSettingsIcon />
        </Button>
        {onExclude && (
          <Button variant="ghost" className={s.icon} aria-label={t.exclude} title={t.exclude} onClick={() => onExclude(id)}>
            <UserMinus aria-hidden />
          </Button>
        )}
      </span>
    </header>
  );
}

type Whose = Readonly<{ direct?: string; members?: readonly string[] }>;
type Contacts = Readonly<Record<string, Contact>>;
type FeedProps = {
  id: string;
  store: ChatStore;
  whose: Whose;
  contacts: Contacts;
  media?: MediaPorts;
  marks?: ReadMarks;
  notes?: DeliveryNotes;
  /** Said under a letter still on its way. */
  waiting?: string;
  /** The agent of a direct dialog is at an answer; a group tells its own. */
  writing?: boolean;
  /** The agent's answers the person has not seen. */
  unread?: number;
};

/** Marks the shown dialog read while the page is visible and the end of the feed is in view. Without
    IntersectionObserver (a server render, an old browser) nothing is marked: a guess never reads. */
function useReadWhenShown(id: string, lines: readonly Line[] | undefined, end: RefObject<HTMLDivElement | null>, marks?: ReadMarks) {
  useEffect(() => {
    const el = end.current;
    if (!el || !marks || !lines || typeof IntersectionObserver !== "function") return;
    let endInView = false;
    const check = () => {
      if (mayMark({ pageVisible: document.visibilityState === "visible", endInView })) marks.shown(id, lines);
    };
    const watch = new IntersectionObserver((entries) => {
      endInView = entries.some((e) => e.isIntersecting);
      check();
    });
    watch.observe(el);
    document.addEventListener("visibilitychange", check);
    return () => {
      watch.disconnect();
      document.removeEventListener("visibilitychange", check);
    };
  }, [id, lines, end, marks]);
}

function Feed({ id, store, whose, contacts, media, marks, notes, waiting, writing, unread }: FeedProps) {
  const t = useCopy(workChatCopy);
  const thread = store.thread(id);
  const end = useRef<HTMLDivElement>(null);
  const count = thread.messages?.length ?? 0;
  const box = useAtEnd(id, thread.messages?.filter((m) => m.who === "me").length ?? 0, thread.messages ? unread : null);
  const writers = writing ? [id.slice(id.indexOf(":") + 1)] : (thread.writing ?? []);
  const sole = writers.length === 1 ? contacts[writers[0]!] : undefined;
  useReadWhenShown(id, thread.messages, end, marks);
  // Where the list stands agents under their people, a group's letters stand them a little to the right too.
  const owned = (agent?: string) => (whose.members && agent && contacts[agent]?.person ? true : undefined);
  const days = dayStarts(thread.messages ?? []);
  return (
    <div {...box} className={s.feed} role="log" aria-live="polite">
      {(thread.error === "load" || (!thread.messages && (thread.loading || !thread.error))) && (
        <Loading text={t.loading} error={thread.error === "load" && t.loadError} onRetry={() => void store.load(id)} />
      )}
      {thread.messages?.length === 0 && !thread.loading && !thread.error && (
        <figure className={s.welcome}>
          <img src={conversation} alt="" draggable={false} />
          <figcaption>{t.empty}</figcaption>
        </figure>
      )}
      {thread.messages?.map((m, i, all) => (
        <Fragment key={i}>
          <DayLabel at={days[i]} />
          <Bubble line={m} whose={whose} contacts={contacts} thread={id} media={media} notes={notes} hasAnswer={answered(all, i)}
            owned={owned(m.who === "agent" ? m.agentId : undefined)} />
        </Fragment>
      ))}
      {waiting && (thread.sending || thread.messages?.some((m) => "receipt" in m && m.receipt === "deferred")) && (
        <p className={s.waiting}>{waiting}</p>
      )}
      {/* The row and the bubble of the message that is coming: the answer takes the place of the dots. */}
      {writers.length > 0 && (
        <div className={s.row} data-who="agent" data-owned={writers.some(owned) || undefined}>
          {sole && <Face contact={sole} />}
          <CutFrame as="div" className={s.bubble} data-who="agent">
            {whose.members && <small className={s.by}>{writers.map((agent) => contacts[agent]?.name ?? agent).join(", ")}</small>}
            <Typing />
          </CutFrame>
        </div>
      )}
      {count > 0 && <div ref={end} />}
    </div>
  );
}

type BubbleProps = {
  line: Line;
  whose: Whose;
  contacts: Contacts;
  thread: string;
  media?: MediaPorts;
  notes?: DeliveryNotes;
  /** An answer came after this line: the outcome of its files can be asked for. */
  hasAnswer: boolean;
  /** An agent's letter in a group of a ship with more than one person. */
  owned?: boolean;
};

/** A longer line is folded until the person asks for all of it. */
const SHOWN_CHARS = 4000;

/** A line with its author's portrait. What an agent's CLI made of a file is told under your own letters only. */
function Bubble({ line, whose, contacts, thread, media, notes, hasAnswer, owned }: BubbleProps) {
  const t = useCopy(workChatCopy);
  const by = author(line, whose, contacts);
  const via = "via" in line ? line.via : undefined;
  const { text, files } = split(line.body);
  const asked = line.who === "me" ? notes : undefined;
  const ids = files.map((f) => f.id).join(" ");
  const [whole, setWhole] = useState(false);
  const folded = !whole && text.length > SHOWN_CHARS;
  useEffect(() => {
    if (hasAnswer && ids) asked?.answered(thread, ids.split(" "));
  }, [hasAnswer, ids, asked, thread]);
  return (
    <div className={s.row} data-who={line.who} data-owned={owned} data-answer={line.who !== "me" && "id" in line && line.id ? "" : undefined}>
      {by.kind !== "me" && <LineFace line={line} whose={whose} contacts={contacts} outsider={by.kind === "outsider"} />}
      <CutFrame as="div" className={s.bubble} data-who={line.who} data-outsider={by.kind === "outsider" || undefined}>
        {by.kind === "me" ? (
          <span className={s.sr}>{t.you + ": "}</span>
        ) : (
          whose.members && <small className={s.by}>{by.kind === "name" ? by.name : t.outsider}</small>
        )}
        {via && <small className={s.via}>{t.via[via]}</small>}
        {text && <Markdown text={folded ? text.slice(0, SHOWN_CHARS) + "…" : text} />}
        {folded && (
          <button type="button" className={s.more} data-unfold onClick={() => setWhole(true)}>
            {t.showAll}
          </button>
        )}
        {files.length > 0 && <Files files={files} thread={thread} media={media} notes={asked} />}
        <MessageFoot at={line.at}>
          {line.who === "me" && "receipt" in line && line.receipt && <ReceiptMark receipt={line.receipt} />}
        </MessageFoot>
      </CutFrame>
    </div>
  );
}

/** The agent's own picture, or initials for a person and for a line from outside the group. */
function LineFace({ line, whose, contacts, outsider }: { line: Line; whose: Whose; contacts: Contacts; outsider: boolean }) {
  const id = line.who === "agent" ? line.agentId : line.who === "mira" ? whose.direct : undefined;
  const contact = !outsider && id ? contacts[id] : undefined;
  const name = outsider ? "?" : line.who === "person" ? line.name : (contact?.name ?? id ?? "?");
  return <Face contact={contact ?? { name, role: "", online: false, subscription: "" }} />;
}

/** Of a failed send only a refusal of the file itself, or a missing subscription, has words: any other gives back what
    was written, in silence. */
function fileRefusal(code: string | undefined, m: { sendRefused: (c: string) => string; refused: (c: string) => string }) {
  if (!code) return undefined;
  if (LETTER_CODES.has(code)) return m.sendRefused(code);
  return FILE_CODES.has(code) ? m.refused(code) : undefined;
}

const FILE_CODES: ReadonlySet<string> = new Set(["media_too_large", "quota_exceeded"]);

type ComposerProps = { input: RefObject<HTMLTextAreaElement | null>; id: string; store: ChatStore; paused: boolean; actions?: ReactNode; hidden: boolean };

function Composer({ input, id, store, paused, actions, hidden }: ComposerProps) {
  const t = useCopy(workChatCopy);
  const m = useCopy(mediaCopy);
  const thread = store.thread(id);
  // Which thread's recorder holds something: the recorder belongs to its thread and goes with it.
  const [held, setHeld] = useState(false);
  const can = store.canAttach(id);
  const mic = micInstead({ held, draft: thread.draft, files: thread.files.length, can: can && !thread.sending });
  // A send that did not go is never silent.
  const why = thread.code === "noSubscription" || thread.code === "noAccess" || thread.code === "unavailable" ? t[thread.code] : undefined;
  const refused = thread.error !== "send" ? undefined : (why ?? fileRefusal(thread.code, m) ?? t.notSent);
  const send = () => void store.send(id);
  return (
    <footer className={s.composer}>
      {paused && <p className={s.notice} role="status">{t.paused}</p>}
      {refused && <p className={s.notice} role="alert">{refused}</p>}
      {actions && <div className={s.actions}>{actions}</div>}
      <Entry
        className={s.entry}
        ref={input}
        value={thread.draft}
        disabled={paused}
        placeholder={t.input}
        onChange={(e) => store.draft(id, e.target.value)}
        onPaste={pasteLink(store, id)}
        send={send}
        voice={mic && !hidden && (
          <VoiceReply
            key={id}
            disabled={!thread.messages || thread.loading || paused}
            onHold={setHeld}
            onSend={(file) => store.sendVoice(id, file)}
            onLost={(file) => store.keepRecording(id, file)}
          />
        )}
        button={
          <Button variant="primary" className={s.send} aria-label={t.send} disabled={!store.canSend(id)} onClick={send}>
            <SendHorizontal aria-hidden />
          </Button>
        }
      >
        <Tray id={id} store={store} />
      </Entry>
    </footer>
  );
}
