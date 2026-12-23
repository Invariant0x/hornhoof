import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, Users, Send, Square, X, NotebookText } from "lucide-react";
import { Button, Notice, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import { copy } from "./copy";
import { MeetingEngine, empty, type Snapshot } from "./engine";
import {
  author,
  participants,
  scopeOf,
  sensitive,
  type MeetingProps,
  type Runtime,
} from "./meeting";
import { meetingLetter, useMeetingFiles } from "./meetingFiles";
import { People, Avatar } from "./People";
import { Transcript } from "./Transcript";
import { Tray, pasteLink } from "./WorkChatMedia";
import { VoiceReply } from "./VoiceReply";
import { micInstead } from "./voicePress";
import s from "./meeting.module.css";

export type { Delivery, DirectedReply, MeetingAction, MeetingProps } from "./meeting";
export default function TeamLog(props: MeetingProps) {
  return <Room key={scopeOf(props.task)} {...props} />;
}

function Room(props: MeetingProps) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const runtime: Runtime = { ...props, roster: participants(props), language };
  const scope = scopeOf(props.task);
  const live = useRef(runtime);
  const engine = useRef<MeetingEngine | undefined>(undefined);
  const [snapshot, setSnapshot] = useState<Snapshot>({
    meeting: empty(scope),
    active: new Set(),
    loaded: false,
    unsaved: false,
  });
  const [invite, toggle] = useState(false);
  const [pending, setPending] = useState(false);
  const [issue, report] = useState(false);
  const [stale, mark] = useState(false);
  const [target, setTarget] = useState("");
  const [draft, write] = useState(props.initialMessageId ? "" : (props.initialMessage ?? ""));
  const [summary, chooseSummary] = useState<string>();
  const handled = useRef(new Set<string>());
  // The composer's files: drafts of this meeting's thread, offered only when the host gave file ports.
  const { files, thread, letter } = useMeetingFiles(scope, live, draft);
  const field = useRef<HTMLTextAreaElement>(null);
  const [held, setHeld] = useState(false);
  const { meeting, loaded, active, fault } = snapshot;
  const { members } = meeting;
  const ids = members.map((m) => m.id);
  const roster = runtime.roster;
  const present = roster.filter((p) => p.route && ids.includes(p.id));
  const lost = present.length !== members.length;
  const readonly = !!props.paused || (!props.ask && !props.deliver);
  const locked = readonly || pending || !!fault || !loaded;
  const blocked = locked || stale || lost;
  const addressed = target ? ids.filter((id) => id === target) : ids;
  const unsafe = sensitive(draft);
  const enroll = invite || !members.length;
  const rosterVersion = JSON.stringify(ids.map((id) => roster.find((p) => p.id === id)?.identity));
  const presentVersion = JSON.stringify(present.map((p) => p.id));

  useLayoutEffect(() => {
    live.current = runtime;
    engine.current?.observe();
  });
  useLayoutEffect(() => {
    const session = new MeetingEngine(scope, () => live.current, setSnapshot);
    engine.current = session;
    void session.load();
    return () => {
      engine.current = undefined;
      session.dispose();
      live.current.onParticipants?.([]);
    };
  }, [scope]);
  useEffect(() => {
    const session = engine.current;
    if (!session || readonly || !loaded || pending || fault || !props.directory) return;
    const current = live.current;
    const key = "init/" + (current.initialMessageId ?? "");
    const launch =
      !!(current.initialIds?.length || current.initialMessageId) && !handled.current.has(key);
    const action =
      current.action && !handled.current.has("action/" + current.action.id) ? current.action : undefined;
    if (!launch && !action) return;
    const id = launch ? current.initialMessageId : action?.id;
    handled.current.add(launch ? key : "action/" + id);
    setPending(true);
    const work = launch
      ? session.initialize(current.initialIds ?? [], current.initialMessage, current.initialMessageId)
      : session.action(action!);
    void work
      .catch(() => false)
      .then((ok) => {
        if (engine.current !== session) return;
        report(!ok);
        setPending(false);
        if (id) live.current.onAction?.(id, ok);
      });
  }, [loaded, pending, fault, readonly, props.initialMessageId, props.initialIds, props.action, !!props.directory]);
  useEffect(() => {
    if (!loaded) return;
    const current = live.current;
    current.onParticipants?.(
      current.roster.filter((p) => p.route && members.some((m) => m.id === p.id)).map((p) => p.id),
    );
  }, [presentVersion, loaded]);
  useEffect(() => {
    let current = true;
    if (lost) {
      mark(false);
      return;
    }
    void Promise.all(present.map(author))
      .then((snapshots) => {
        if (current)
          mark(
            snapshots.some(
              (a) => !members.some((m) => m.id === a.id && m.fingerprint === a.fingerprint),
            ),
          );
      })
      .catch(() => {
        if (current) mark(true);
      });
    return () => {
      current = false;
    };
  }, [rosterVersion, members, lost]);
  useEffect(() => {
    if (snapshot.unsaved) {
      const warn = (event: BeforeUnloadEvent) => {
        event.preventDefault();
        event.returnValue = true;
      };
      window.addEventListener("beforeunload", warn);
      return () => window.removeEventListener("beforeunload", warn);
    }
  }, [snapshot.unsaved]);

  async function change(next: string[]) {
    if (locked) return;
    setPending(true);
    report(false);
    try {
      const ok = await engine.current?.participants(next);
      if (!ok) report(true);
      else if (target && !next.includes(target)) setTarget("");
    } finally {
      setPending(false);
    }
  }
  async function send(event: Parameters<MeetingEngine["send"]>[0]) {
    if (blocked) return false;
    setPending(true);
    report(false);
    try {
      const ok = await engine.current?.send(event);
      if (!ok) report(true);
      return ok;
    } catch {
      report(true);
      return false;
    } finally {
      setPending(false);
    }
  }
  function post() {
    if (summary !== undefined) return;
    const text = meetingLetter(draft, files.ready(thread));
    if (!text || files.busy(thread) || unsafe || !addressed.length || blocked) return;
    void send({ type: "send", mode: "chat", text, to: addressed }).then((ok) => {
      if (ok) {
        files.settle(thread);
        write("");
        field.current?.focus();
      }
    });
  }
  /** A recording is a line of its own, with every refusal of a typed one; the draft and its files stay. */
  async function say(file: File) {
    const { done } = await files.recording(thread, file);
    const text = meetingLetter("", [done]);
    if (!text || !addressed.length || !(await send({ type: "send", mode: "chat", text, to: addressed })))
      throw new Error("the line was not sent");
  }
  const mic = micInstead({ held, draft, files: files.thread(thread).files.length, can: files.canAttach(thread) });
  const warning = snapshot.issue ?? (issue ? "changed" : undefined);
  const currentChat = meeting.lines.some((l) => l.status === "answered");
  const showConnect =
    (lost || readonly || !roster.some((p) => p.route)) && props.onConnect && !props.paused;
  return (
    <section className={s.room} aria-label={t.title}>
      <div className={s.head}>
        {props.onBack && (
          <Button variant="ghost" aria-label={t.back} onClick={props.onBack}>
            <ArrowLeft />
          </Button>
        )}
        <div className={s.title}>
          <strong>{t.title}</strong>
          {(props.task?.title || props.goal) && <small>{props.task?.title || props.goal}</small>}
        </div>
        <Button
          onClick={() => toggle(!invite)}
          aria-expanded={enroll}
          aria-label={t.choose}
          disabled={!loaded||!members.length}
        >
          <Users />
          {t.people} · {ids.length}
        </Button>
        {active.size > 0 && (
          <Button variant="danger" onClick={() => engine.current?.stop("cancelled")}>
            <Square />
            {t.stop}
          </Button>
        )}
      </div>
      {!loaded && !fault && <Notice>{t.load}</Notice>}
      {fault && (
        <div className={s.warning}>
          <Notice error>
            {t[fault]} {snapshot.unsaved && t.unsaved}
          </Notice>
          <Button
            onClick={() => {
              report(false);
              void engine.current?.load();
            }}
          >
            {snapshot.unsaved ? t.sync : t.retry}
          </Button>
        </div>
      )}
      {loaded && (
        <>
          <div className={s.people}>
            {enroll ? (
              <People
                runtime={runtime}
                ids={ids}
                locked={locked}
                change={(next) => {
                  if (!members.length && next.length === 1) toggle(true);
                  void change(next);
                }}
                done={() => toggle(false)}
              />
            ) : (
              <div className={s.chips}>
                {members.map((m) => (
                  <span key={m.id} data-lost={!present.some((p) => p.id === m.id)}>
                    <button
                      type="button"
                      onClick={() => {
                        setTarget(m.id);
                        field.current?.focus();
                      }}
                      title={m.source}
                    >
                      <Avatar runtime={runtime} id={m.id} name={m.name} />
                      <b>{m.name}</b>
                    </button>
                    <button
                      type="button"
                      aria-label={t.remove + " · " + m.name}
                      disabled={locked}
                      onClick={() => void change(ids.filter((id) => id !== m.id))}
                    >
                      <X />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>
          {(lost || warning || stale || readonly) && !fault && (
            <div className={s.warning}>
              <Notice error={lost || !!warning || stale}>
                {props.paused
                  ? t.paused
                  : readonly
                    ? t.access
                    : warning === "capacity"
                      ? t.capacity
                      : warning === "invalid"
                        ? t.invalid
                        : t.changed}
              </Notice>
              {stale && !lost && (
                <Button disabled={locked} onClick={() => void change(ids)}>
                  {t.refresh}
                </Button>
              )}
              {showConnect && <Button onClick={props.onConnect}>{t.connect}</Button>}
            </div>
          )}
          <Transcript
            runtime={runtime}
            snapshot={snapshot}
            locked={blocked}
            send={(e) => void send(e)}
            address={(id) => {
              setTarget(id);
              field.current?.focus();
            }}
          />
          {!!members.length && (
            <form
              className={s.compose}
              onSubmit={(e) => {
                e.preventDefault();
                post();
              }}
            >
              <div className={s.row}>
                <Select
                  className={s.who}
                  value={summary ?? target}
                  aria-label={summary !== undefined ? t.summaryHint : t.recipient}
                  disabled={locked}
                  onChange={(v) => (summary !== undefined ? chooseSummary(v) : setTarget(v))}
                  options={[
                    { value: "", label: summary !== undefined ? t.summaryHint : t.group },
                    ...members.map((m) => ({ value: m.id, label: "@" + m.name })),
                  ]}
                />
                {summary !== undefined && (
                  <Button variant="ghost" aria-label={t.close} onClick={() => chooseSummary(undefined)}>
                    <X />
                  </Button>
                )}
                <Button
                  variant={summary !== undefined ? "primary" : "ghost"}
                  disabled={
                    blocked ||
                    !!active.size ||
                    !currentChat ||
                    (summary !== undefined && !ids.includes(summary))
                  }
                  title={t.summaryHint}
                  onClick={() => {
                    if (summary === undefined) {
                      chooseSummary(target);
                      return;
                    }
                    void send({
                      type: "send",
                      mode: "summary",
                      to: [summary],
                      text: t.summaryRequest,
                    }).then((ok) => {
                      if (ok) chooseSummary(undefined);
                    });
                  }}
                >
                  <NotebookText />
                  {t.summary}
                </Button>
              </div>
              {summary === undefined && (
                <>
                  <Tray id={thread} store={files} />
                  <div className={s.entry}>
                    <textarea
                      rows={1}
                      ref={field}
                      maxLength={1600}
                      aria-label={t.input}
                      placeholder={t.input}
                      autoComplete="off"
                      value={draft}
                      readOnly={locked}
                      onChange={(e) => write(e.target.value)}
                      onPaste={locked ? undefined : pasteLink(files, thread)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                          e.preventDefault();
                          post();
                        }
                      }}
                    />
                    {mic ? (
                      <VoiceReply
                        disabled={blocked || !addressed.length}
                        onHold={setHeld}
                        onSend={say}
                        onLost={(file) => files.keepRecording(thread, file)}
                      />
                    ) : (
                      <Button
                        type="submit"
                        variant="primary"
                        aria-label={t.send}
                        title={t.send}
                        disabled={blocked || unsafe || !letter || files.busy(thread) || !addressed.length}
                      >
                        <Send />
                      </Button>
                    )}
                  </div>
                  {unsafe ? (
                    <Notice error>{t.secret}</Notice>
                  ) : (
                    <small>
                      {t.cost} · {addressed.length}.{" "}
                      {members.length > 1 && props.deliver ? t.extra : t.saved}
                    </small>
                  )}
                </>
              )}
            </form>
          )}
        </>
      )}
    </section>
  );
}

