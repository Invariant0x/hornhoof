// Adapted from Hornhoof V1 ui/PhoneScreen.tsx. The local owner explicitly
// opens live view from the card of the phone; there is no video in the background, no recording and no auto-resume.
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { Home, ArrowLeft, MonitorSmartphone } from "lucide-react";
import { Button, Notice, Field } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import {
  act,
  frame,
  gesture,
  point,
  problem,
  validInput,
  video,
  type Opened,
  type Operation,
  type Point,
  type Problem,
} from "./client";
import { Draft } from "./Draft";
import { draw } from "./video";
import s from "./phones.module.css";

type Props = { phone: Opened; onEnd: (reason?: Problem) => void; draft?: string };
type Size = { width: number; height: number };
type Send = (op: Operation) => Promise<boolean>;
/** The video is drawn on the canvas; a browser or a phone that cannot do it gets pictures. */
type Shown = { video: true; size: Size } | { video: false; url: string; size: Size };

function PhoneFrame({
  shown,
  canvas,
  send,
}: {
  shown: Shown | undefined;
  canvas: RefObject<HTMLCanvasElement | null>;
  send: Send;
}) {
  const t = useCopy(copy);
  const drag = useRef<{ id: number; at: number; start: Point; x: number; y: number } | undefined>(undefined);
  function where(e: PointerEvent<HTMLElement>) {
    if (!shown) return;
    const rect = e.currentTarget.getBoundingClientRect();
    return point(rect, shown.size.width, shown.size.height, e.clientX, e.clientY);
  }
  function down(e: PointerEvent<HTMLElement>) {
    if (!e.isPrimary || e.button !== 0) return;
    const start = where(e);
    if (!start) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { id: e.pointerId, at: e.timeStamp, start, x: e.clientX, y: e.clientY };
  }
  function release(e: PointerEvent<HTMLElement>) {
    const d = drag.current;
    if (!d || e.pointerId !== d.id) return;
    drag.current = undefined;
    const end = where(e);
    if (!end || e.type !== "pointerup") return;
    void send(gesture(d.start, end, Math.hypot(e.clientX - d.x, e.clientY - d.y), e.timeStamp - d.at));
  }
  const pointer = {
    onContextMenu: (e: MouseEvent) => e.preventDefault(),
    onPointerDown: down,
    onPointerUp: release,
    onPointerCancel: release,
    onLostPointerCapture: release,
  };
  return (
    <figure className={s.frame}>
      {shown?.video === false ? (
        <img alt={t.live} src={shown.url} draggable={false} referrerPolicy="no-referrer" {...pointer} />
      ) : (
        <canvas role="img" aria-label={t.live} ref={canvas} hidden={!shown} {...pointer} />
      )}
    </figure>
  );
}

export function PhoneScreen({ phone, onEnd, draft }: Props) {
  const t = useCopy(copy);
  const [shown, setShown] = useState<Shown>();
  const [drafting, setDrafting] = useState(false);
  const [issue, setIssue] = useState<Problem>();
  const [text, setText] = useState("");
  const [notice, setNotice] = useState<"typed" | "opened">();
  const canvas = useRef<HTMLCanvasElement>(null);
  const sendRef = useRef<Send | undefined>(undefined);
  const send = useCallback<Send>((op) => sendRef.current?.(op) ?? Promise.resolve(false), []);

  useEffect(() => {
    const controller = new AbortController();
    const signal = controller.signal;
    let pictureUrl = "";
    let stopped = false;
    const ended = () => stopped || signal.aborted || document.hidden;
    const terminate = (reason?: Problem) => {
      if (stopped) return;
      stopped = true;
      controller.abort();
      onEnd(reason);
    };
    // One press after another, in the order made; none waits for a picture.
    let sent: Promise<unknown> = Promise.resolve();
    sendRef.current = (op) => {
      setIssue(undefined);
      setNotice(undefined);
      const done = sent.then(async () => {
        if (ended()) return false;
        try {
          await act(phone.session, op, signal);
          if (op.kind === "text") setNotice("typed");
          if (op.kind === "draft") setNotice("opened");
          return true;
        } catch (error) {
          if (ended()) return false;
          const code = problem(error);
          if (["invalid", "text", "photo", "share"].includes(code)) setIssue(code);
          else terminate(code);
          return false;
        }
      });
      sent = done;
      return done;
    };
    async function watch() {
      let moving = "VideoDecoder" in window;
      while (!ended()) {
        if (moving && canvas.current) {
          // Another video after a turned or dropped one.
          const stream = await video(phone.session, signal).catch((error) => {
            if (problem(error) !== "screen") throw error;
          });
          if (!stream) {
            moving = false;
            continue;
          }
          const { width, height, body } = stream;
          const size = { width, height };
          moving = await draw(body, canvas.current, () => setShown({ video: true, size }));
          void body.cancel().catch(() => {});
          continue;
        }
        const image = await frame(phone.session, signal);
        const url = URL.createObjectURL(image);
        const preview = new Image();
        preview.src = url;
        try {
          await preview.decode();
        } catch {
          URL.revokeObjectURL(url);
          return terminate("screen");
        }
        if (ended()) return URL.revokeObjectURL(url);
        if (pictureUrl) URL.revokeObjectURL(pictureUrl);
        pictureUrl = url;
        setShown({ video: false, url, size: { width: preview.naturalWidth, height: preview.naturalHeight } });
      }
    }
    void watch().catch((error) => {
      if (!ended()) terminate(problem(error));
    });
    return () => {
      controller.abort();
      sendRef.current = undefined;
      if (pictureUrl) URL.revokeObjectURL(pictureUrl);
    };
  }, [phone.session, onEnd]);

  const allowed = validInput(text);
  return (
    <section className={s.control} aria-label={t.live}>
      {!shown && (
        <div className={s.empty} role="status">
          <MonitorSmartphone />
          {t.loading}
        </div>
      )}
      <PhoneFrame shown={shown} canvas={canvas} send={send} />
      <div className={s.tools}>
        <p>{t.gesture}</p>
        <div className={s.row}>
          <Button onClick={() => void send({ kind: "key", key: "back" })}>
            <ArrowLeft />
            {t.back}
          </Button>
          <Button onClick={() => void send({ kind: "key", key: "home" })}>
            <Home />
            {t.home}
          </Button>
        </div>
        <Notice error>{issue && t[issue]}</Notice>
        <Notice>{notice && t[notice]}</Notice>
        <Field
          className={s.typing}
          label={t.keyboard}
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          maxLength={512}
          value={text}
          onChange={(e) => setText(e.target.value)}
          hint={text && !allowed ? t.text : t.inputHint}
        />
        <Button
          disabled={!allowed}
          onClick={async () => {
            // Cleared at once, so that a second press types nothing twice.
            setText("");
            if (!(await send({ kind: "text", text }))) setText((now) => now || text);
          }}
        >
          {t.enter}
        </Button>
        {draft !== undefined && (
          <Draft
            initial={draft}
            disabled={drafting}
            send={async (op) => {
              setDrafting(true);
              try {
                return await send(op);
              } finally {
                setDrafting(false);
              }
            }}
          />
        )}
      </div>
    </section>
  );
}
