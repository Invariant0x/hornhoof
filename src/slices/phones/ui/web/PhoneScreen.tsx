// Adapted from Hornhoof V1 ui/PhoneScreen.tsx. The local owner explicitly
// opens live view; there are no background frames, recordings or auto-resume.
import { useCallback, useEffect, useRef, useState, type PointerEvent } from "react";
import { Eye, Home, ArrowLeft, ShieldCheck, MonitorSmartphone } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import { copy } from "./copy";
import {
  act,
  frame,
  gesture,
  point,
  problem,
  validInput,
  type Opened,
  type Operation,
  type Point,
  type Problem,
} from "./client";
import { Draft } from "./Draft";
import s from "./phones.module.css";

type Props = { phone: Opened; onEnd: (reason?: Problem) => void; draft?: string };
type Display = { sequence: number; url: string; at: Date };
type Send = (op: Operation, from?: number) => Promise<boolean>;

function PhoneFrame({
  picture,
  send,
  hold,
  failed,
  disabled,
}: {
  picture: Display;
  send: Send;
  hold: (on: boolean) => void;
  failed: () => void;
  disabled: boolean;
}) {
  const { language } = useLocale();
  const t = useCopy(copy);
  const drag = useRef<
    { id: number; at: number; start: Point; x: number; y: number; sequence: number } | undefined
  >(undefined);
  function where(e: PointerEvent<HTMLImageElement>) {
    const el = e.currentTarget;
    return point(el.getBoundingClientRect(), el.naturalWidth, el.naturalHeight, e.clientX, e.clientY);
  }
  function down(e: PointerEvent<HTMLImageElement>) {
    if (disabled || !e.isPrimary || e.button !== 0) return;
    const start = where(e);
    if (!start) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    hold(true);
    drag.current = {
      id: e.pointerId,
      at: e.timeStamp,
      start,
      x: e.clientX,
      y: e.clientY,
      sequence: picture.sequence,
    };
  }
  function release(e: PointerEvent<HTMLImageElement>) {
    const d = drag.current;
    if (!d || e.pointerId !== d.id) return;
    drag.current = undefined;
    hold(false);
    const end = where(e);
    if (disabled || !end || e.type !== "pointerup") return;
    void send(
      gesture(d.start, end, Math.hypot(e.clientX - d.x, e.clientY - d.y), e.timeStamp - d.at),
      d.sequence,
    );
  }
  return (
    <figure className={s.frame}>
      <img
        alt={t.live}
        src={picture.url}
        draggable={false}
        referrerPolicy="no-referrer"
        onError={failed}
        onContextMenu={(e) => e.preventDefault()}
        onPointerDown={down}
        onPointerUp={release}
        onPointerCancel={release}
        onLostPointerCapture={release}
      />
      <figcaption>
        {t.last}{" "}
        <time dateTime={picture.at.toISOString()}>{picture.at.toLocaleTimeString(language)}</time>
      </figcaption>
    </figure>
  );
}

export function PhoneScreen({ phone, onEnd, draft }: Props) {
  const t = useCopy(copy);
  const [watching, setWatching] = useState(false);
  const [picture, setPicture] = useState<Display>();
  const [busy, setBusy] = useState(false);
  const [issue, setIssue] = useState<Problem>();
  const [text, setText] = useState("");
  const [notice, setNotice] = useState<"typed" | "opened">();
  const drag = useRef(false);
  const sendRef = useRef<Send | undefined>(undefined);
  const terminateRef = useRef<((reason?: Problem) => void) | undefined>(undefined);
  const send = useCallback<Send>((op, seq) => sendRef.current?.(op, seq) ?? Promise.resolve(false), []);

  useEffect(() => {
    if (!watching) {
      const idle = window.setTimeout(() => onEnd("gone"), 30000);
      return () => window.clearTimeout(idle);
    }
    const controller = new AbortController();
    const signal = controller.signal;
    let pictureUrl = "";
    let sequence = 0;
    let next = 0;
    let working = false;
    let loading: Promise<void> | undefined;
    let stopped = false;
    const ended = () => stopped || signal.aborted || document.hidden;
    const terminate = (reason?: Problem) => {
      if (stopped) return;
      stopped = true;
      window.clearTimeout(next);
      controller.abort();
      onEnd(reason);
    };
    terminateRef.current = terminate;
    function schedule(delay = 1500) {
      window.clearTimeout(next);
      if (!ended())
        next = window.setTimeout(() => {
          if (working || drag.current) schedule(250);
          else void refresh();
        }, delay);
    }
    async function load() {
      if (ended()) return;
      const latest = await frame(phone.session, signal);
      if (ended()) return;
      const url = URL.createObjectURL(latest.image);
      const preview = new Image();
      preview.src = url;
      try {
        await preview.decode();
      } catch {
        URL.revokeObjectURL(url);
        if (!ended()) terminate("screen");
        return;
      }
      if (ended()) {
        URL.revokeObjectURL(url);
        return;
      }
      if (pictureUrl) URL.revokeObjectURL(pictureUrl);
      pictureUrl = url;
      sequence = latest.sequence;
      setPicture({ sequence, url, at: latest.at });
    }
    function refresh() {
      if (loading) return loading;
      loading = load()
        .catch((error) => {
          if (!ended()) terminate(problem(error));
        })
        .finally(() => {
          loading = undefined;
          if (!working && !ended()) schedule();
        });
      return loading;
    }
    sendRef.current = async (op, from) => {
      if (working || !sequence || ended()) return false;
      working = true;
      setBusy(true);
      setIssue(undefined);
      setNotice(undefined);
      window.clearTimeout(next);
      let needsFrame = false;
      try {
        if (loading) await loading;
        if (ended()) return false;
        if (from !== undefined && from !== sequence) {
          setIssue("stale");
          return false;
        }
        needsFrame = true;
        await act(phone.session, sequence, op, signal);
        if (ended()) return false;
        if (op.kind === "text") setNotice("typed");
        if (op.kind === "draft") setNotice("opened");
        return true;
      } catch (error) {
        if (ended()) return false;
        const code = problem(error);
        if (["invalid", "stale", "busy", "text", "photo", "share"].includes(code)) setIssue(code);
        else {
          needsFrame = false;
          terminate(code);
        }
        return false;
      } finally {
        if (!ended() && needsFrame) await refresh();
        working = false;
        if (!ended()) {
          setBusy(false);
          schedule();
        }
      }
    };
    void refresh();
    return () => {
      controller.abort();
      window.clearTimeout(next);
      sendRef.current = undefined;
      terminateRef.current = undefined;
      drag.current = false;
      if (pictureUrl) URL.revokeObjectURL(pictureUrl);
    };
  }, [phone.session, onEnd, watching]);

  if (!watching)
    return (
      <div className={s.ready}>
        <ShieldCheck />
        <div>
          <strong>
            {t.ready} · {phone.device.wireless ? t.wireless : t.usb}
          </strong>
          <p>{phone.device.wireless ? t.wirelessHint : t.usbHint}</p>
          <p>{t.private}</p>
        </div>
        <Button variant="primary" onClick={() => setWatching(true)}>
          <Eye />
          {t.show}
        </Button>
      </div>
    );
  if (!picture)
    return (
      <div className={s.empty} role="status">
        <MonitorSmartphone />
        {t.loading}
      </div>
    );
  const allowed = validInput(text);
  return (
    <section className={s.control} aria-label={t.live}>
      <PhoneFrame
        picture={picture}
        disabled={busy}
        send={send}
        hold={(on) => {
          drag.current = on;
        }}
        failed={() => (terminateRef.current ?? onEnd)("screen")}
      />
      <div className={s.tools}>
        <p>{t.gesture}</p>
        <div className={s.row}>
          <Button disabled={busy} onClick={() => void send({ kind: "key", key: "back" })}>
            <ArrowLeft />
            {t.back}
          </Button>
          <Button disabled={busy} onClick={() => void send({ kind: "key", key: "home" })}>
            <Home />
            {t.home}
          </Button>
        </div>
        <Notice error>{issue && t[issue]}</Notice>
        <Notice>{notice && t[notice]}</Notice>
        <label className={s.typing}>
          {t.keyboard}
          <input
            type="text"
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            maxLength={512}
            value={text}
            onChange={(e) => setText(e.target.value)}
            readOnly={busy}
          />
          <small>{text && !allowed ? t.text : t.inputHint}</small>
        </label>
        <Button
          disabled={!allowed || busy}
          onClick={async () => {
            if (await send({ kind: "text", text })) setText("");
          }}
        >
          {t.enter}
        </Button>
        {draft !== undefined && <Draft initial={draft} send={send} disabled={busy} />}
      </div>
    </section>
  );
}
