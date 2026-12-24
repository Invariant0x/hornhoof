// State of the work chat (F08 messenger), kept apart from React so every rule can be tested:
// one thread per key (a direct dialog with an agent or a department group: its draft survives
// switching, its lines are loaded anew when it is opened again), one send in flight per thread, the history handed to `send` is the
// feed before the new message, a failed send gives the text back unless the letter was saved, and an answer always
// lands in the thread it was asked in. Files of a direct dialog are uploaded before the send and go with
// the letter as trailing marker lines; a failed send gives them back with the text.

import type { GroupMessage, Receipt } from "@contract";
import { MAX_FILES, addressOf, compose, mediaCode, type FileSource, type MediaFile, type MediaPorts } from "./attachments";
import { Listeners } from "./listeners";
import { followed, wasSaved } from "./receipts";

/** A line of a direct dialog; `id` is the letter's id when the server has one (READ). */
export type Message = { who: "mira" | "me"; body: string; id?: string; receipt?: Receipt; at?: number };
export type Messages = Array<Message>;
export type Via = NonNullable<GroupMessage["via"]>;
/** A line of any feed: a direct reply is `mira`, a group reply names its agent. */
export type Line = Message | GroupMessage;

export type ThreadKey = Readonly<{ kind: "direct" | "group"; id: string }>;
export const keyOf = (t: ThreadKey) => t.kind + ":" + t.id;

/** A file in the composer: on its way to the server, ready to go with the letter, or refused. */
export type Pending = Readonly<{
  key: string;
  name: string;
  size: number;
  state: "uploading" | "ready" | "failed";
  file?: MediaFile;
  error?: string;
}>;

export type Thread = Readonly<{
  messages?: readonly Line[];
  draft: string;
  files: readonly Pending[];
  loading: boolean;
  sending: boolean;
  /** Who of a group is at an answer now. */
  writing?: readonly string[];
  error?: "load" | "send";
  /** The machine code of the last refusal, when the server gave one. */
  code?: string;
}>;

export type ChatPorts = {
  /** The latest lines; with `after`, only those that came after that line (a group). */
  load: (key: string, after?: string) => Promise<Line[] & { writing?: readonly string[] }>;
  /** Sends once; resolves to the replies to append. `clientId` is one per send, for idempotency. `told` takes
      what becomes of this letter. */
  send: (key: string, text: string, history: Line[], clientId: string, told?: (r: Receipt) => void) => Promise<Line[]>;
  /** Whether writing in this thread is closed. */
  paused: (key: string) => boolean;
  /** The host's file ports for a thread; without them the chat offers no files there. */
  media?: (key: string) => MediaPorts | undefined;
};

let sends = 0;
/** One id per send, so a repeated request is recognised as the same one. */
export function newClientId() {
  sends += 1;
  const random = globalThis.crypto?.randomUUID?.() ?? Math.random().toString(36).slice(2);
  return random + "-" + sends;
}

const THREADS = /^(direct|group|meeting):/;
const EMPTY: Thread = { draft: "", files: [], loading: false, sending: false };
/** A group's lines with what came: each id once, in the server's order, lines it has not named yet at the end. */
function joined(lines: readonly Line[], came: readonly Line[]) {
  const known = new Set(lines.map((m) => m.id));
  const fresh = came.filter((m) => m.body && !(m.id && known.has(m.id)));
  return [...lines, ...fresh].sort((a, b) => (a.id && b.id ? a.id.localeCompare(b.id) : Number(!a.id) - Number(!b.id)));
}
/** The newest line id among the lines the host gave. */
const newest = (lines: readonly Line[], from?: string) =>
  lines.reduce<string | undefined>((last, m) => (m.id && (!last || m.id > last) ? m.id : last), from);
const ready = (files: readonly Pending[]) => files.flatMap((f) => (f.state === "ready" && f.file ? [f.file] : []));

export class ChatStore {
  private readonly threads = new Map<string, Thread>();
  private readonly loads = new Map<string, number>();
  private readonly uploads = new Map<string, AbortController>();
  /** Per thread, the letter whose send failed: the same words again are the same letter to the server. */
  private readonly unanswered = new Map<string, Readonly<{ body: string; clientId: string }>>();
  /** A recording that went up, so another try of its letter uploads nothing and is the same request. */
  private readonly recordings = new WeakMap<File, Readonly<{ done: MediaFile; clientId: string }>>();
  /** READ: per thread, the newest line id the host knows of, and the one id a reload was made for. */
  private readonly wanted = new Map<string, string>();
  private readonly reloadedFor = new Map<string, string>();
  /** Per group, the newest line a reading has given: your own line from the answer of the POST never moves it. */
  private readonly readTo = new Map<string, string | undefined>();
  private shown?: string;
  private revision?: string;
  private readonly listeners = new Listeners();
  private version = 0;

  constructor(private readonly ports: ChatPorts) {}

  readonly subscribe = this.listeners.subscribe;

  readonly snapshot = () => this.version;

  thread(id: string): Thread {
    return this.threads.get(id) ?? EMPTY;
  }

  /** A hidden window keeps its drafts. Returning or refreshing the same dialog reads its history
      in place, so a transient failure leaves the last successful read on screen. */
  open(id: string | undefined, revision?: string) {
    const switched = this.shown !== undefined && this.shown !== id;
    const refresh = this.shown === undefined || this.revision !== revision;
    this.shown = id;
    this.revision = revision;
    if (!id) return;
    const t = this.thread(id);
    if (t.sending || (!refresh && (t.loading || (t.messages && !switched)))) return;
    if (switched && t.messages) this.put(id, { messages: undefined });
    void this.load(id);
  }

  /** READ: the newest line id of this thread from the host's summary. An id that is not among the
      loaded lines is loaded once, after a load or a send in flight; the same id is never asked again. */
  fresh(id: string, latest: string | undefined) {
    if (latest) this.wanted.set(id, latest);
    else this.wanted.delete(id);
    this.check(id);
  }

  private check(id: string) {
    const want = this.wanted.get(id);
    const t = this.thread(id);
    if (this.shown !== id || !want || !t.messages || t.loading || t.sending || this.reloadedFor.get(id) === want) return;
    if (t.messages.some((m) => m.who === "mira" && m.id === want)) return;
    this.reloadedFor.set(id, want);
    void this.load(id);
  }

  /** Loads (or, after a failed load, reloads) the conversation; an older answer never wins. */
  async load(id: string) {
    const token = (this.loads.get(id) ?? 0) + 1;
    this.loads.set(id, token);
    this.put(id, { loading: true, error: undefined });
    try {
      const messages = await this.ports.load(id);
      if (this.loads.get(id) === token) {
        this.readTo.set(id, newest(messages));
        this.put(id, { messages: [...messages], writing: messages.writing, loading: false });
        this.check(id);
      }
    } catch {
      if (this.loads.get(id) === token) this.put(id, { loading: false, error: "load" });
    }
  }

  /** The open group reads what came after its last line: answers one by one, and what others wrote. */
  async poll(id: string) {
    const t = this.thread(id);
    if (!t.messages || t.loading || t.sending) return;
    const after = this.readTo.get(id);
    let came: Line[] & { writing?: readonly string[] };
    try {
      came = await this.ports.load(id, after);
    } catch {
      return; // The next turn asks again.
    }
    const now = this.thread(id);
    if (!now.messages || now.loading || now.sending) return;
    this.readTo.set(id, newest(came, after));
    const messages = joined(now.messages, came);
    if (messages.length > now.messages.length || String(came.writing ?? "") !== String(now.writing ?? "")) this.put(id, { messages, writing: came.writing });
  }

  draft(id: string, text: string) {
    this.put(id, { draft: text });
  }

  canSend(id: string) {
    const t = this.thread(id);
    const settled = t.files.every((f) => f.state === "ready");
    const content = t.draft.trim() !== "" || t.files.length > 0;
    // A refused letter gives its files back beside those added meanwhile: the extra ones are removed by hand.
    const fits = t.files.length <= MAX_FILES;
    return Boolean(t.messages) && !t.loading && !t.sending && !this.ports.paused(id) && settled && fits && content;
  }

  /** Files go into a direct dialog, a department group and a meeting: whatever the host's ports are given for. */
  canAttach(id: string) {
    const t = this.thread(id);
    return Boolean(this.ports.media?.(id)) && THREADS.test(id) && !this.ports.paused(id) && t.files.length < MAX_FILES;
  }

  /** Uploads a file as a draft of this dialog. A file over the limit is refused without sending it. */
  async attach(id: string, file: File) {
    const media = this.ports.media?.(id);
    if (!media || !this.canAttach(id)) return;
    const base = { name: file.name, size: file.size };
    if (file.size > media.maxBytes) {
      return this.putFiles(id, [...this.thread(id).files, { ...base, key: newClientId(), state: "failed", error: "media_too_large" }]);
    }
    await this.add(id, media, base, (signal) => media.upload(id, file, signal));
  }

  /** The address of a file of this thread, to show it before the letter goes. */
  address(id: string, file: string) {
    return addressOf(this.ports.media?.(id), id, file);
  }

  /** The list of the project's files, where the host can give it and attach one of them here. */
  library(id: string) {
    const media = this.ports.media?.(id);
    return media?.take ? media.files : undefined;
  }

  /** A file the project already has becomes a draft of this dialog; nothing is sent again. */
  async take(id: string, source: FileSource, known?: Readonly<{ name: string; size: number }>) {
    const media = this.ports.media?.(id);
    const take = media?.take;
    if (!media || !take || !this.canAttach(id)) return;
    await this.add(id, media, { name: known?.name ?? "", size: known?.size ?? 0 }, (signal) => take(id, source, signal));
  }

  /** A pasted text that is the address of a project file is attached instead of typed: whether it was. */
  takeLink(id: string, text: string) {
    const media = this.ports.media?.(id);
    const source = media?.take && media.link?.(text);
    if (!source || !this.canAttach(id)) return false;
    void this.take(id, source);
    return true;
  }

  /** A chip from the request to the server's draft. A chip removed meanwhile leaves no draft behind. */
  private async add(
    id: string,
    media: MediaPorts,
    base: Readonly<{ name: string; size: number }>,
    make: (signal: AbortSignal) => Promise<MediaFile>,
  ) {
    const key = newClientId();
    const abort = new AbortController();
    this.uploads.set(key, abort);
    this.putFiles(id, [...this.thread(id).files, { ...base, key, state: "uploading" }]);
    try {
      const done = await make(abort.signal);
      if (this.pending(id, key)) this.update(id, key, { state: "ready", file: done, name: base.name || done.name, size: done.size });
      else void media.remove(id, done.id).catch(() => undefined);
    } catch (e) {
      if (this.pending(id, key)) this.update(id, key, { state: "failed", error: mediaCode(e) ?? "upload_failed" });
    } finally {
      this.uploads.delete(key);
    }
  }

  /** The files of the thread that are ready to go with a letter, in the order they were added. */
  ready(id: string): MediaFile[] {
    return ready(this.thread(id).files);
  }

  /** Whether a file of the thread is still uploading or was refused, so a letter must wait. */
  busy(id: string) {
    return this.thread(id).files.some((f) => f.state !== "ready");
  }

  /** A letter was sent: the files that went with it leave the composer and the server keeps them. */
  settle(id: string, sent: readonly MediaFile[]) {
    const went = new Set(sent.map((f) => f.id));
    this.putFiles(id, this.thread(id).files.filter((f) => !f.file || !went.has(f.file.id)));
  }

  /** Takes a file out of the composer: an upload is cancelled, an uploaded draft is removed. */
  detach(id: string, key: string) {
    const file = this.pending(id, key);
    if (!file) return;
    this.uploads.get(key)?.abort();
    this.putFiles(id, this.thread(id).files.filter((f) => f.key !== key));
    const media = this.ports.media?.(id);
    if (file.file && media) void media.remove(id, file.file.id).catch(() => undefined);
  }

  /** Sends the draft once. Resolves to whether the letter was taken: it went through, or was saved. */
  async send(id: string) {
    if (!this.canSend(id)) return false;
    const before = this.thread(id);
    const text = compose(before.draft, ready(before.files));
    const history = [...(before.messages ?? [])];
    const mine: Line = { who: "me", body: text, at: Date.now() };
    this.put(id, { messages: [...history, mine], draft: "", files: [], sending: true, error: undefined, code: undefined });
    const own = this.follow(id, mine);
    try {
      await this.post(id, text, history, newClientId(), own);
      return true;
    } catch (e) {
      this.giveBack(id, own.line(), before, mediaCode(e));
      this.check(id);
      return false;
    }
  }

  private follow(id: string, line: Line) {
    return followed(line, () => this.thread(id).messages, (messages) => this.put(id, { messages }));
  }

  /** One letter to the host. Resolves once it is taken: at its receipt, or at the answer if that comes first. A
      saved letter is taken though its answer was lost. The field is free from then on; the answer comes later. */
  private post(id: string, body: string, history: Line[], clientId: string, own: ReturnType<ChatStore["follow"]>) {
    return new Promise<void>((taken, refused) => {
      let freed = false;
      const again = this.unanswered.get(id);
      const letter = again?.body === body ? again.clientId : clientId;
      const free = () => {
        if (!freed) {
          this.unanswered.delete(id);
          this.put(id, { sending: false });
        }
        freed = true;
        taken();
      };
      const told = (receipt: Receipt) => {
        own.told(receipt);
        free();
      };
      this.ports.send(id, body, history, letter, told).then(
        (replies) => {
          this.answered(id, replies, own.line(), freed);
          free();
          this.check(id);
        },
        (e) => {
          // A letter already in the box is never given back to the field: it would be sent twice.
          if (!freed && !wasSaved(e)) {
            // An id the server has under other content would be refused for ever.
            if (mediaCode(e) === "client_id_reused") this.unanswered.delete(id);
            else this.unanswered.set(id, { body, clientId: letter });
            return refused(e);
          }
          free();
          this.check(id);
        },
      );
    });
  }

  /** The answer of one letter. If the conversation moved on since (another letter, another answer, a reading anew),
      it is read from the host, which has each answer once and in its place: two letters can share one answer. */
  private answered(id: string, replies: Line[], mine: Line, freed: boolean) {
    const t = this.thread(id);
    let now = t.messages ?? [];
    // A group gives your own line back as saved: it takes the place of the one shown at once, and keeps its time.
    if (replies.some((r) => r.who === "me")) {
      now = now.filter((m) => m !== mine);
      replies = replies.map((r) => (r.who === "me" ? { ...r, at: mine.at } : r));
    }
    else if (freed && !t.sending && (t.loading || now.at(-1) !== mine)) return void this.load(id);
    const messages = id.startsWith("group:") ? joined(now, replies) : [...now, ...replies.filter((r) => r.body)];
    this.put(id, { messages });
  }

  /** A recording as a draft of this thread, uploaded once. */
  async recording(id: string, file: File) {
    const kept = this.recordings.get(file);
    if (kept) return kept;
    const media = this.ports.media?.(id);
    if (!media || !THREADS.test(id) || this.ports.paused(id)) throw new Error("files are closed here");
    if (file.size > media.maxBytes) throw Object.assign(new Error("media_too_large"), { code: "media_too_large" });
    const made = { done: await media.upload(id, file), clientId: newClientId() };
    this.recordings.set(file, made);
    return made;
  }

  /** Sends a recording as a letter of its own: the draft and the files of the composer are not touched. A refusal
      takes the line back and rejects, so the recorder keeps the recording; a saved letter counts as given. */
  async sendVoice(id: string, file: File) {
    const t = this.thread(id);
    if (!t.messages || t.loading || t.sending || this.ports.paused(id)) throw new Error("not now");
    this.put(id, { sending: true, error: undefined, code: undefined });
    let own: ReturnType<ChatStore["follow"]> | undefined;
    try {
      const { done, clientId } = await this.recording(id, file);
      const body = compose("", [done]);
      const history = [...(this.thread(id).messages ?? [])];
      const mine: Line = { who: "me", body, at: Date.now() };
      this.put(id, { messages: [...history, mine] });
      own = this.follow(id, mine);
      await this.post(id, body, history, clientId, own);
    } catch (e) {
      const line = own?.line();
      const messages = this.thread(id).messages?.filter((m) => m !== line);
      this.put(id, { messages, sending: false, error: "send", code: mediaCode(e) });
      this.check(id);
      throw e;
    }
  }

  /** A refused recording whose recorder went away waits in the composer as a ready file. */
  keepRecording(id: string, file: File) {
    const done = this.recordings.get(file)?.done;
    if (!done) return;
    const chip: Pending = { key: newClientId(), name: done.name, size: done.size, state: "ready", file: done };
    this.putFiles(id, [...this.thread(id).files, chip]);
  }

  /** A failed send keeps the text and the files: the text goes back to the draft, before anything
      typed since; the files, which the server keeps as drafts, go back to the composer. */
  private giveBack(id: string, mine: Line, before: Thread, code?: string) {
    const now = this.thread(id);
    const text = before.draft.trim();
    const draft = now.draft && text ? text + "\n" + now.draft : text || now.draft;
    const messages = (now.messages ?? []).filter((m) => m !== mine);
    this.put(id, { messages, draft, files: [...before.files, ...now.files], sending: false, error: "send", code });
  }

  private pending(id: string, key: string) {
    return this.thread(id).files.find((f) => f.key === key);
  }

  private update(id: string, key: string, patch: Partial<Pending>) {
    this.putFiles(id, this.thread(id).files.map((f) => (f.key === key ? { ...f, ...patch } : f)));
  }

  private putFiles(id: string, files: readonly Pending[]) {
    this.put(id, { files });
  }

  private put(id: string, patch: Partial<Thread>) {
    this.threads.set(id, { ...this.thread(id), ...patch });
    this.version += 1;
    this.listeners.notify();
  }
}

export type Contact = Readonly<{
  name: string;
  role: string;
  online: boolean;
  subscription: string;
  image?: string;
  /** Where the picture sits on its sheet; with `avatar` the sheet is the crew atlas of 5x5 faces, without it a 3x3 one. */
  position?: string;
  avatar?: number;
  task?: string;
  /** Whose agent this is; the list stands it under that person. */
  person?: Readonly<{ id: string; name: string }>;
  /** Dismissed or excluded: no longer in any group, but its past lines keep its name. */
  left?: boolean;
}>;

/** Agents whose name, role or task contains the query (case and outer spaces ignored), in the host's order. */
export function matching(contacts: Readonly<Record<string, Contact>>, query: string) {
  const q = query.trim().toLocaleLowerCase();
  return Object.keys(contacts).filter((id) => {
    if (!q) return true;
    const c = contacts[id];
    return !!c && [c.name, c.role, c.task ?? "", c.person?.name ?? ""].some((v) => v.toLocaleLowerCase().includes(q));
  });
}

/** Ticks of a new group: toggling keeps the host's order and drops ids that are no longer contacts. */
export function toggled(ids: readonly string[], id: string, contacts: Readonly<Record<string, Contact>>) {
  const next = ids.includes(id) ? ids.filter((v) => v !== id) : [...ids, id];
  return Object.keys(contacts).filter((v) => next.includes(v));
}

/** Initials for an agent without a picture. */
export function initials(name: string) {
  return (
    name
      .trim()
      .split(/\s+/)
      .slice(0, 2)
      .map((n) => Array.from(n)[0] ?? "")
      .join("")
      .toUpperCase() || "·"
  );
}

/** Only a picture of this product (data URL of an image, blob, or a path of this site) is shown. */
export function localImage(image?: string) {
  return Boolean(image && /^(data:image\/(?:png|webp|jpeg);base64,|blob:|\/(?!\/)|\.\/)/i.test(image));
}

export type Pane = "list" | "dialog";
export type PaneEvent = "select" | "back";

/** Which screen a narrow window shows. A wide one shows both, so a turn of the phone keeps the
    screen the person was on: the pane is not derived from the width. */
export function nextPane(_pane: Pane, event: PaneEvent): Pane {
  return event === "back" ? "list" : "dialog";
}

/** The screen shown and the dialog the address named when it was set ("" for none). */
export type PaneState = Readonly<{ pane: Pane; routed: string }>;

/** A new address shows its screen: the conversation it names, or the list. The same address keeps
    what the person did since (back, a pick). The host's own pick of a first agent for the
    wide list is no address and never comes here. */
export function routedPane(state: PaneState | undefined, routed: string): PaneState {
  if (state && state.routed === routed) return state;
  return { pane: routed ? "dialog" : "list", routed };
}

/** The pane a narrow window shows: a messaging service's panel takes the conversation's place. */
export function shownPane(pane: Pane, panel: boolean): Pane {
  return panel ? "dialog" : pane;
}

/** The pane after a service's panel: the conversation that is open, the list only when none is. */
export function afterService(pane: Pane, open: boolean): Pane {
  return open ? "dialog" : pane;
}

export type Group = Readonly<{ name: string; members: readonly string[] }>;

/** Department groups whose name or members' names contain the query, in the host's order. */
export function matchingGroups(
  groups: Readonly<Record<string, Group>>,
  contacts: Readonly<Record<string, Contact>>,
  query: string,
) {
  const q = query.trim().toLocaleLowerCase();
  return Object.keys(groups).filter((id) => {
    const g = groups[id];
    if (!g) return false;
    const names = g.members.map((m) => contacts[m]?.name ?? m);
    return !q || [g.name, ...names].some((v) => v.toLocaleLowerCase().includes(q));
  });
}

/** Who a line is shown from. In a group only a member the server listed is named as the sender:
    a line naming an agent outside the group is shown as from outside it, never under that name. */
export type Author = { kind: "me" } | { kind: "name"; name: string } | { kind: "outsider" };

export function author(
  line: Line,
  thread: Readonly<{ direct?: string; members?: readonly string[] }>,
  contacts: Readonly<Record<string, Contact>>,
): Author {
  if (line.who === "me") return { kind: "me" };
  if (line.who === "person") return { kind: "name", name: line.name };
  const id = line.who === "agent" ? line.agentId : thread.direct;
  if (!id || (thread.members && !thread.members.includes(id) && !contacts[id]?.left)) return { kind: "outsider" };
  return { kind: "name", name: contacts[id]?.name ?? id };
}
