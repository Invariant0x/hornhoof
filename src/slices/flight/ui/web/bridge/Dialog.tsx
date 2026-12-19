import { tr } from "./labels";
import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowUpRight } from "lucide-react";
import { Notice } from "#controls";
import panel from "../assets/bridge/panel.svg";
import type { Contact, Transcript } from "./communications";
import styles from "./Bridge.module.css";

export type Mode = "note" | "chat" | "hidden";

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
  add,
}: {
  notice: string;
  reply: (message: string) => string | Promise<string>;
  portrait: string;
  person: Contact;
  floating: boolean;
  readOnly?: boolean;
  greeting: boolean;
  tools?: ReactNode;
  actionBar?: ReactNode;
  messages: Transcript;
  add: (next: Transcript) => void;
  mode: Mode;
  change: (mode: Mode) => void;
}) {
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [failure, setFailure] = useState("");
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
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [expanded, history, sending, failure]);
  async function submit(e: FormEvent) {
    e.preventDefault();
    const body = draft.trim();
    if (!body || sending) return;
    setFailure("");
    setSending(true);
    try {
      const answer = await reply(body);
      if (!alive.current) return;
      add([...latest.current.slice(-58), { who: "me", body }, { who: "mira", body: answer }]);
      setDraft("");
    } catch (error) {
      if (alive.current)
        setFailure(error instanceof Error && error.message ? error.message : tr("Нет ответа от сервиса."));
    } finally {
      if (alive.current) setSending(false);
    }
  }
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
      <div className={styles.message}>
        <div className={styles.officer}>
          <i data-away={!person.online} /> <b>{person.name.toUpperCase()}</b>
          <span title={person.role}>{person.role}</span>
        </div>
        {expanded ? (
          <p
            className={styles.context}
            title={[person.subscription, person.room, person.task, person.status].filter(Boolean).join(" · ")}
          >
            <span>
              {person.online ? tr("В сети") : tr("Вне сети")} · {person.subscription}
            </span>
            <span>{person.status ?? person.room ?? tr("На борту")}</span>
            {person.task && <span>{person.task}</span>}
          </p>
        ) : (
          <>
            <p role="status">
              {readOnly
                ? (person.room ?? person.status ?? tr("На борту"))
                : notice || person.task || person.status || tr("На связи")}
            </p>
            {!readOnly && <button className={styles.openChat} onClick={() => change("chat")}>
              {tr("Открыть чат")} <ArrowUpRight size={16} />
            </button>}
          </>
        )}
      </div>
      {!expanded && !readOnly && mode !== "hidden" && (
        <button tabIndex={-1} aria-hidden="true" className={styles.cover} onClick={() => change("chat")} />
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
          {notice && <div>{notice}</div>}
          {history.map(({ who, body }, i) => (
            <div key={i} data-who={who}>
              {body}
            </div>
          ))}
          {sending && <div data-who="me">{draft.trim()}</div>}
          {sending && <div role="status">{tr("Печатает…")}</div>}
          <Notice error>{failure}</Notice>
        </div>
        {actionBar}
        <form onSubmit={submit}>
          <input
            ref={input}
            readOnly={sending}
            aria-busy={sending}
            value={sending ? "" : draft}
            maxLength={4000}
            placeholder={tr("Сообщение · ") + person.name + "…"}
            aria-label={tr("Сообщение · ") + person.name}
            onChange={(e) => setDraft(e.target.value)}
          />
          <button
            disabled={!draft.trim() || sending}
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
        </form>
      </div>
    </aside>
  );
}
