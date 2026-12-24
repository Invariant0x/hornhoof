import { useCopy, useLocale } from "#locale";
import { Button, Markdown, Select, Typing } from "#controls";
import { CornerDownRight, RotateCcw } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { copy } from "./copy";
import { lineState } from "./lineState";
import { Avatar } from "./People";
import { split, type MediaPorts } from "./attachments";
import { meetingKey } from "./meetingFiles";
import { Files } from "./WorkChatMedia";
import { ReceiptMark } from "./ReceiptMark";
import type { Line, Runtime, Change } from "./meeting";
import type { Snapshot } from "./engine";
import s from "./meeting.module.css";
type Command = Extract<Change, { type: "retry" | "follow" }>;
type Props = {
  runtime: Runtime;
  snapshot: Snapshot;
  locked: boolean;
  send: (event: Command) => void;
  address: (id: string) => void;
};

/** What a line says; the captain's own lines carry files, a marker in an agent's reply stays text. */
function Words({ line, scope, media }: { line: Line; scope: string; media?: MediaPorts }) {
  const { text, files } = line.status === "captain" ? split(line.text) : { text: line.text, files: [] };
  return (
    <>
      {text && <Markdown text={text} />}
      {files.length > 0 && <Files files={files} thread={meetingKey(scope)} media={media} />}
    </>
  );
}

function Bubble({ line, runtime, snapshot, locked, send, address }: { line: Line } & Props) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const { meeting, active } = snapshot;
  const own = line.status === "captain";
  const parent = meeting.lines.find((l) => l.id === line.replyTo);
  const replies = own ? meeting.lines.filter((l) => l.replyTo === line.id) : [];
  const recipients = replies.map((l) => l.author.name);
  // The journal knows no more than this: every addressee answered, so every one of them read it.
  const read = replies.length > 0 && replies.every((l) => l.status === "answered");
  const peers = meeting.members.filter(
    (p) => p.id !== line.author.id && runtime.roster.some((a) => a.id === p.id && a.route),
  );
  const pending = line.status === "pending" && active.has(line.id);
  const member = meeting.members.some((p) => p.id === line.author.id);
  const { gone, canRetry } = lineState(line, meeting, runtime.roster, pending, runtime.directory?.members ?? []);
  const responded = line.status === "answered";
  const caption =
    line.status === "captain" || line.status === "answered"
      ? ""
      : line.status === "pending"
        ? pending ? "" : t.interrupted
        : gone && line.status === "unavailable"
          ? t.gone
          : t[line.status];
  const [target, setTarget] = useState("");
  return (
    <article className={s.line} data-own={own} data-pending={pending}>
      <Avatar id={line.author.id} name={line.author.name} runtime={runtime} />
      <div className={s.bubble}>
        <div className={s.byline}>
          {own || !member || gone ? (
            <strong>{line.author.name || t.captain}</strong>
          ) : (
            <button
              type="button"
              title={t.recipient + " · " + line.author.name}
              onClick={() => address(line.author.id)}
            >
              {line.author.name}
            </button>
          )}
          <time
            dateTime={new Date(line.at).toISOString()}
            title={new Date(line.at).toLocaleString(language)}
          >
            {new Date(line.at).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" })}
          </time>
          {read && <ReceiptMark receipt="read" />}
        </div>
        {!own && <small>{line.author.source}</small>}
        {own && recipients.length > 0 && (
          <small className={s.address} title={recipients.join(", ")}>
            → {recipients.slice(0, 4).join(", ")}
            {recipients.length > 4 && " +" + (recipients.length - 4)}
          </small>
        )}
        {parent && parent.status !== "captain" && (
          <small className={s.address}>
            <CornerDownRight />
            {line.automatic ? t.forwarded : t.reply} · {parent.author.name}
          </small>
        )}
        {line.mode === "summary" && responded && <span className={s.label}>{t.summaryTitle}</span>}
        <Words line={line} scope={meeting.scope} media={runtime.media} />
        {line.truncated && <small>{t.truncated}</small>}
        {caption && <span className={s.caption}>{caption}</span>}
        {pending && <Typing />}
        {canRetry && (
          <Button
            variant="ghost"
            className={s.inline}
            title={t.again}
            disabled={locked}
            onClick={() => send({ type: "retry", id: line.id })}
          >
            <RotateCcw />
            {t.resume}
          </Button>
        )}
        {responded && peers.length > 0 && (
          <details className={s.follow}>
            <summary>{t.follow}</summary>
            <div className={s.row}>
              <Select
                className={s.who}
                aria-label={t.recipient}
                value={target}
                disabled={locked}
                onChange={setTarget}
                options={[
                  { value: "", label: t.recipient },
                  ...peers.map((p) => ({ value: p.id, label: p.name })),
                ]}
              />
              <Button
                disabled={locked || !peers.some((p) => p.id === target)}
                onClick={() => send({ type: "follow", parent: line.id, to: target })}
              >
                {t.reply}
              </Button>
            </div>
          </details>
        )}
      </div>
    </article>
  );
}

export function Transcript(props: Props) {
  const t = useCopy(copy);
  const { lines, members } = props.snapshot.meeting;
  const ref = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const [limit, show] = useState(40);
  useLayoutEffect(() => {
    const box = ref.current;
    if (box && pinned.current) box.scrollTop = box.scrollHeight;
  }, [lines]);
  return (
    <div
      role="log"
      className={s.transcript}
      aria-label={t.title}
      aria-live="polite"
      ref={ref}
      onScroll={(e) => {
        const el = e.currentTarget;
        pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
      }}
    >
      {lines.length > limit && (
        <Button variant="ghost" onClick={() => show(limit + 40)}>
          {t.more}
        </Button>
      )}
      {lines.length === 0 && <p className={s.empty}>{members.length ? t.empty : t.noOne}</p>}
      {lines.slice(-limit).map((line) => (
        <Bubble key={line.id} line={line} {...props} />
      ))}
    </div>
  );
}

