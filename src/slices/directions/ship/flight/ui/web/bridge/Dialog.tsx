import { tr } from "./labels";
import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowUpRight } from "lucide-react";
import { Markdown, Notice, Typing } from "#controls";
import type { BridgeVoice, Receipt } from "@contract";
import panel from "../assets/bridge/panel.svg";
import type { Contact, Transcript } from "./communications";
import { latestReply, readThrough, useReadThrough } from "./radioPreview";
import { fileRefusal, outgoing, wasSaved } from "./outgoing";
import { ReceiptMark } from "./ReceiptMark";
import styles from "./Bridge.module.css";

export type Mode = "note" | "chat" | "hidden";

/** The voice reply of this dialog: the host's components, and the way to send one recording to this person. */
export type DialogVoice = BridgeVoice & {
  agentId: string;
  send: (file: File, told?: (r: Receipt) => void) => Promise<{ body: string; answer: string }>;
};

/** The microphone stands where the arrow does while the chat is open and the field is empty or blank; while the
    recorder holds something not sent yet it stays there whatever is typed, or the recording would be lost. */
export const showsMicrophone = (voice: unknown, expanded: boolean, draft: string, held = false) =>
  !!voice && expanded && (held || !draft.trim());

/** What a voice reply needs of the dialog: whether it may start, its log, and what to show of the outcome. */
type VoiceSink = {
  busy: boolean;
  transcript: () => Transcript;
  add: (next: Transcript) => void;
  alive: () => boolean;
  show: (failure: string, sending: boolean) => void;
};

/** One recording, one letter. A refusal is thrown on, so the recording is kept for another try; a saved letter
    counts as given. */
export async function sendVoiceReply(voice: Pick<DialogVoice, "send">, file: File, sink: VoiceSink) {
  if (sink.busy) throw new Error(tr("Нет ответа от сервиса."));
  sink.show("", true);
  const line = outgoing(sink);
  try {
    const { body, answer } = await voice.send(file, line.told);
    if (sink.alive()) line.put(body, { who: "mira", body: answer });
  } catch (error) {
    if (!wasSaved(error)) {
      if (sink.alive()) sink.show(fileRefusal(error), false);
      throw error;
    }
    const { body } = error as { body?: unknown };
    if (typeof body === "string" && sink.alive()) line.put(body);
  }
  if (sink.alive()) sink.show("", false);
}

export function resolvePortrait(person: Contact, _portrait = "", _greeting = false) {
  const position =
    person.position ??
    (person.avatar !== undefined
      ? `${(person.avatar % 5) * 25}% ${Math.floor(person.avatar / 5) * 25}%`
      : undefined);
  if (person.image && position) {
    return {
      kind: "sprite" as const,
      image: person.image,
      position,
      size: person.avatar !== undefined ? "500% 500%" : undefined,
    };
  }
  if (person.image) return { kind: "image" as const, src: person.image };
  return { kind: "letter" as const, letter: person.name.trim()[0]?.toUpperCase() ?? "" };
}

export function Dialog({
  mode,
  change,
  notice,
  reply,
  portrait,
  person,
  floating,
  readOnly = false,
  greeting,
  tools,
  actionBar,
  messages,
  preview,
  signal = false,
  voice,
  onRead,
  add,
}: {
  notice: string;
  /** `told` takes what becomes of this letter. */
  reply: (message: string, told?: (r: Receipt) => void) => string | Promise<string>;
  portrait: string;
  person: Contact;
  floating: boolean;
  readOnly?: boolean;
  greeting: boolean;
  tools?: ReactNode;
  actionBar?: ReactNode;
  messages: Transcript;
  preview?: string;
  signal?: boolean;
  /** Without it (a guest, a build without voice) the button is the arrow whatever is typed. */
  voice?: DialogVoice;
  onRead?: (id: string) => void;
  add: (next: Transcript) => void;
  mode: Mode;
  change: (mode: Mode) => void;
}) {
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState<false | "text" | "voice">(false);
  const [held, setHeld] = useState(false);
  const [failure, setFailure] = useState("");
  // The receipt of the line still on its way.
  const [going, setGoing] = useState<Receipt>();
  const history = messages;
  const latest = useRef(messages);
  latest.current = messages;
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const log = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const expanded = mode === "chat";
  const face = resolvePortrait(person, portrait, greeting);
  const note = preview ?? latestReply(history);
  const action = note ? tr("Ответить") : tr("Открыть чат");
  useReadThrough(log, expanded ? readThrough(history) : undefined, onRead);
  useLayoutEffect(() => {
    if (!expanded) return;
    const el = log.current!;
    const observer = new ResizeObserver(() => {
      el.scrollTop = el.scrollHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [expanded]);
  useLayoutEffect(() => {
    if (!expanded) return;
    if (!window.matchMedia("(pointer: coarse)").matches) input.current?.focus({ preventScroll: true });
  }, [expanded]);
  useLayoutEffect(() => {
    if (!expanded) return;
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [expanded, history, sending, failure]);
  const mine = () => ({ transcript: () => latest.current, add, alive: () => alive.current });
  async function submit(e: FormEvent) {
    e.preventDefault();
    const body = draft.trim();
    if (!body || sending) return;
    setFailure("");
    setGoing(undefined);
    setSending("text");
    const line = outgoing(mine(), setGoing);
    try {
      const answer = await reply(body, line.told);
      if (!alive.current) return;
      line.put(body, { who: "mira", body: answer });
      setDraft("");
    } catch (error) {
      // Not saved: the text is still in the field, and that is all there is to say.
      if (alive.current && wasSaved(error)) {
        line.put(body);
        setDraft("");
      }
    } finally {
      if (alive.current) setSending(false);
    }
  }
  const sendVoice = (to: DialogVoice, file: File) =>
    sendVoiceReply(to, file, {
      busy: !!sending,
      ...mine(),
      show: (text, on) => {
        setFailure(text);
        setSending(on && "voice");
      },
    });
  return (
    <aside
      className={styles.dialog}
      aria-label={tr("Личный чат · ") + person.name}
      data-mode={mode}
      data-overlay={floating || undefined}
      inert={mode === "hidden"}
    >
      <img className={styles.panel} alt="" src={panel} />
      <div className={styles.portrait}>
        {face.kind === "sprite" ? (
          <span
            role="img"
            aria-label={person.name}
            className={styles.face}
            style={{
              backgroundImage: "url(" + face.image + ")",
              backgroundPosition: face.position,
              backgroundSize: face.size,
            }}
          />
        ) : face.kind === "image" ? (
          <img src={face.src} alt={person.name} />
        ) : (
          <span className={styles.letter} aria-label={person.name}>
            {face.letter}
          </span>
        )}
      </div>
      {expanded && tools}
      <div className={styles.message} data-signal={signal && !!note && mode === "note" || undefined}>
        <div className={styles.officer}>
          <i data-away={!person.online} /> <b>{person.name.toUpperCase()}</b>
          {(expanded || readOnly) && <span title={person.role}>{person.role}</span>}
        </div>
        {expanded ? (
          <p
            className={styles.context}
            title={[person.subscription, person.room, person.task, person.status].filter(Boolean).join(" · ")}
          >
            <span>
              {person.online ? tr("В сети") : tr("Не в сети")} · {person.subscription}
            </span>
            <span>{person.status ?? person.room ?? tr("На борту")}</span>
            {person.task && <span>{person.task}</span>}
          </p>
        ) : readOnly ? (
          <p>{person.room ?? person.status ?? tr("На борту")}</p>
        ) : (
          <>
            <p key={history.at(-1)?.id} className={styles.excerpt} role="status" aria-atomic="true">{note}</p>
            <span className={styles.openChat} aria-hidden="true">{action} <ArrowUpRight size={16} /></span>
          </>
        )}
      </div>
      {mode === "note" && !readOnly && (
        <button
          type="button"
          className={styles.cover}
          aria-label={action + " · " + person.name}
          aria-expanded={false}
          onClick={() => change("chat")}
        />
      )}
      <button
        className={styles.fold}
        aria-label={expanded ? tr("Свернуть чат") : tr("Скрыть сообщение")}
        onClick={() => change(expanded ? "note" : "hidden")}
      >
        <svg viewBox="0 0 48 23" fill="none" aria-hidden="true">
          <path d="M0 .7H48M2 .7 11 20H37L46 .7" fill="#182d40" stroke="#486a83" strokeWidth="1.3" />
          <path d="M16 7.5 22 13h4l6-5.5" stroke="currentColor" strokeWidth="1.7" />
        </svg>
      </button>
      <div className={styles.thread} inert={!expanded}>
        <div ref={log} className={styles.log} role="log" aria-label={tr("История чата")}>
          {expanded && history.map(({ who, body, receipt }, i) => (
            <div key={i} data-who={who}>
              {voice && who === "me" ? <voice.Body body={body} agentId={voice.agentId} /> : <Markdown text={body} />}
              {who === "me" && <ReceiptMark receipt={receipt} />}
            </div>
          ))}
          {sending === "text" && (
            <div data-who="me">
              <Markdown text={draft.trim()} />
              <ReceiptMark receipt={going} />
            </div>
          )}
          {sending ? <div><Typing /></div> : null}
        </div>
        {/* The system's words are nobody's line: they stay out of the log. The status region is always there, so that
            what appears in it is announced. */}
        <div className={styles.connection} role="status" aria-live="polite">
          {notice ? <p>{notice}</p> : null}
        </div>
        <Notice error>{failure}</Notice>
        {actionBar}
        <form onSubmit={submit}>
          <input
            ref={input}
            readOnly={!!sending}
            aria-busy={!!sending}
            data-held={held || undefined}
            value={sending === "text" ? "" : draft}
            maxLength={4000}
            placeholder={tr("Сообщение · ") + person.name + "…"}
            aria-label={tr("Сообщение · ") + person.name}
            onChange={(e) => setDraft(e.target.value)}
          />
          {voice && showsMicrophone(voice, expanded, draft, held) ? (
            <span className={styles.voice}>
              <voice.Record onSend={(file) => sendVoice(voice, file)} onHold={setHeld} disabled={!!sending} />
            </span>
          ) : (
            <button
              disabled={!draft.trim() || !!sending}
              aria-label={tr("Отправить")}
              onPointerDown={(event) => event.preventDefault()}
            >
              <svg viewBox="0 0 32 24" fill="none" aria-hidden="true">
                <path
                  d="M4 3.5 28 12 4 20.5 9 12Z"
                  stroke="currentColor"
                  strokeWidth="1.7"
                  fill="currentColor"
                  fillOpacity=".1"
                />
                <path d="M9 12H20" stroke="currentColor" strokeWidth="1.7" />
              </svg>
            </button>
          )}
        </form>
      </div>
    </aside>
  );
}
