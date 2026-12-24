// The one voice recorder of every composer: the work chat, the meeting and, handed over by the host through the
// contract, a small chat that is not this slice's own. Its button stands where that composer's send arrow does and is
// held to record; a row with the live wave covers the field meanwhile. No text is sent with a recording and nothing is
// transcribed.
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as KeyEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { ChevronLeft, Mic, SendHorizontal, Trash2 } from "lucide-react";
import { Button, CutFrame, clock } from "#controls";
import { useCopy } from "#locale";
import { split, type MediaPorts } from "./attachments";
import { mediaCopy } from "./mediaCopy";
import { VoicePress, type PressView } from "./voicePress";
import { isRecording, type VoiceState } from "./voice";
import { Wave } from "./Wave";
import { Files, useSeconds, useVoice } from "./WorkChatMedia";
import s from "./workChatMedia.module.css";

export { sendRecorded } from "./sendRecorded";

/** There is something to lose: the microphone is being asked for or records, or a recording is not sent yet. */
export const holds = (kind: VoiceState["kind"]) => isRecording(kind) || kind === "recorded";

type Press = Pick<VoicePress, "down" | "up" | "interrupt" | "cancel" | "retry">;
type ControlsProps = {
  state: VoiceState;
  seconds: number;
  view: PressView;
  press: Press;
  stream?: MediaStream;
  disabled?: boolean;
};

/** How far to the left the held button is pulled to throw the recording away. */
const PULL_PX = 96;

/** The button's hold by a finger, a mouse or a key. How far it is pulled goes to CSS (`--pull`, `--near`). */
function useHold(press: Press, root: RefObject<HTMLSpanElement | null>) {
  const from = useRef<number | undefined>(undefined);
  const pull = (dx: number) => {
    root.current?.style.setProperty("--pull", dx + "px");
    root.current?.style.setProperty("--near", Math.min(1, -dx / PULL_PX).toFixed(2));
  };
  const key = (e: KeyEvent) => e.key === " " || e.key === "Enter";
  return {
    onPointerDown: (e: PointerEvent<HTMLButtonElement>) => {
      if (e.button !== 0) return;
      // No text selection, and the field keeps its caret.
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      from.current = e.clientX;
      pull(0);
      press.down();
    },
    onPointerMove: (e: PointerEvent) => {
      if (from.current === undefined) return;
      const dx = Math.min(0, e.clientX - from.current);
      pull(dx);
      if (dx > -PULL_PX) return;
      from.current = undefined;
      press.cancel();
    },
    onPointerUp: () => {
      from.current = undefined;
      press.up();
    },
    // After a release this finds nothing held.
    onLostPointerCapture: () => {
      from.current = undefined;
      press.interrupt();
    },
    onKeyDown: (e: KeyEvent) => {
      if (!key(e)) return;
      e.preventDefault();
      if (e.repeat) return;
      pull(0);
      press.down();
    },
    onKeyUp: (e: KeyEvent) => {
      if (!key(e)) return;
      e.preventDefault();
      press.up();
    },
    onBlur: () => press.interrupt(),
    onContextMenu: (e: { preventDefault: () => void }) => e.preventDefault(),
  };
}

type Stage = "live" | "sent" | "cancelled" | "hint";

/** The least room from the circle's middle to the edge of the screen. */
const EDGE_PX = 50;

/** What grows out of the held button. It lies in the top layer: no composer's frame or clipping cuts it. */
function Orb({ stage, root }: { stage: Stage; root: RefObject<HTMLSpanElement | null> }) {
  const t = useCopy(mediaCopy);
  const orb = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = orb.current;
    const at = root.current?.querySelector("[data-mic]")?.getBoundingClientRect();
    if (!el || !at) return;
    // A button at the very edge of a phone: the circle stands a little inwards, whole.
    el.style.left = Math.min(at.left + at.width / 2, document.documentElement.clientWidth - EDGE_PX) + "px";
    el.style.top = at.top + at.height / 2 + "px";
    el.showPopover?.();
  }, [root]);
  return (
    <span ref={orb} popover="manual" className={s.orb} data-stage={stage}>
      {stage === "hint" ? (
        <CutFrame className={s.hint} role="status">
          {t.hold}
        </CutFrame>
      ) : (
        <>
          <span className={s.loud} aria-hidden>
            <i className={s.halo} />
            <i className={s.ring} data-ring />
            <i className={s.ring} data-ring />
            <i className={s.ring} data-ring />
          </span>
          <span className={s.disc} aria-hidden>
            <Mic />
          </span>
        </>
      )}
    </span>
  );
}

/** The row over the field: the bin, the time, the wave and, while held, the way out. */
function Row({ state, seconds, view, press, stream, onLevel }: ControlsProps & { onLevel: (level: number) => void }) {
  const t = useCopy(mediaCopy);
  const held = holds(state.kind);
  const live = isRecording(state.kind);
  const lasted = state.kind === "recorded" ? state.seconds : seconds;
  return (
    <CutFrame className={s.bar} data-exit={held ? undefined : "cancelled"}>
      <Button
        variant="ghost"
        className={s.tool + " " + s.bin}
        aria-label={t.cancelRecording}
        title={t.cancelRecording}
        disabled={view.busy}
        onClick={() => press.cancel()}
      >
        <Trash2 aria-hidden />
      </Button>
      {held && <i className={s.dot} data-off={!live || undefined} aria-hidden />}
      {held && (
        <small className={s.time} role="status" aria-label={t.recording(lasted)}>
          {clock(lasted)}
        </small>
      )}
      <Wave stream={stream} onLevel={onLevel} />
      {(held || view.ended) && (
        <small className={s.slide} data-off={!live || undefined}>
          <ChevronLeft aria-hidden />
          <span>{t.slide}</span>
        </small>
      )}
    </CutFrame>
  );
}

/** What the recorder shows for its state; it only calls what it is given. */
export function VoiceControls({ state, seconds, view, press, stream, disabled }: ControlsProps) {
  const t = useCopy(mediaCopy);
  const root = useRef<HTMLSpanElement>(null);
  const hold = useHold(press, root);
  const held = holds(state.kind);
  const live = isRecording(state.kind);
  const stage: Stage | undefined = live ? "live" : (view.ended ?? (view.hint ? "hint" : undefined));
  // While sending is closed, a recording under way can still be ended; a finished one waits.
  const off = view.busy || (disabled && !live);
  // The louder the voice, the larger the rings and the faster they run.
  const loud = useCallback((level: number) => {
    root.current?.style.setProperty("--level", level.toFixed(2));
    for (const ring of root.current?.querySelectorAll("[data-ring]") ?? [])
      for (const run of ring.getAnimations()) run.updatePlaybackRate(0.7 + level * 1.8);
  }, []);
  return (
    <span className={s.voice} ref={root}>
      {state.kind === "error" && (
        <span className={s.problem}>
          <small role="alert">{t.voice(state.code)}</small>
          {state.code !== "unsupported" && (
            <Button variant="secondary" className={s.action} aria-label={t.retry} onClick={() => press.retry()}>
              {t.retry}
            </Button>
          )}
        </span>
      )}
      {(held || view.ended === "cancelled") && <Row {...{ state, seconds, view, press, stream }} onLevel={loud} />}
      <Button
        variant="primary"
        className={s.mic}
        data-mic
        data-live={live || undefined}
        aria-label={held ? t.send : t.record}
        title={held ? t.send : t.record}
        disabled={off}
        // A screen reader often sends a click alone, with no press around it: it sends the kept recording.
        onClick={(e: MouseEvent) => {
          if (e.detail !== 0 || state.kind !== "recorded") return;
          press.down();
          press.up();
        }}
        {...hold}
      >
        {state.kind === "recorded" ? <SendHorizontal aria-hidden /> : <Mic aria-hidden />}
      </Button>
      {stage && <Orb stage={stage} root={root} />}
    </span>
  );
}

export type VoiceReplyProps = {
  onSend: (file: File) => Promise<void>;
  disabled?: boolean;
  /** Told true while `holds`, and false when that ends or this goes away. */
  onHold?: (held: boolean) => void;
  /** A refused recording that goes away with this recorder, so the composer can keep it. */
  onLost?: (file: File) => void;
};

/** The microphone is released when this goes away (the chat is folded or closed) as well as on cancel and after sending. */
export function VoiceReply({ onSend, disabled, onHold, onLost }: VoiceReplyProps) {
  const { voice, state } = useVoice();
  const seconds = useSeconds(state);
  // A send ends after later renders: what is called then must be the newest.
  const latest = useRef({ onSend, onLost });
  latest.current = { onSend, onLost };
  const [press] = useState(
    () =>
      new VoicePress(voice, {
        send: (file) => latest.current.onSend(file),
        lost: (file) => latest.current.onLost?.(file),
      }),
  );
  const view = useSyncExternalStore(press.subscribe, press.view, press.view);
  useEffect(() => press.connect(), [press]);
  const held = holds(state.kind);
  useEffect(() => {
    if (!held) return;
    onHold?.(true);
    return () => onHold?.(false);
  }, [held, onHold]);
  const live = isRecording(state.kind);
  useEffect(() => {
    // A finished recording is not lost to an Esc meant for something else: only the bin removes it.
    if (!live) return;
    // Ahead of the chat around it: Esc ends the recording, not the chat.
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      press.cancel();
    };
    const away = () => press.interrupt();
    window.addEventListener("keydown", escape, true);
    window.addEventListener("blur", away);
    return () => {
      window.removeEventListener("keydown", escape, true);
      window.removeEventListener("blur", away);
    };
  }, [live, press]);
  return <VoiceControls {...{ state, seconds, view, press, disabled }} stream={voice.live()} />;
}

/** One of your own lines: its text as it is, and the files its letter carries (a voice reply plays in place). */
export function FileBody({ body, thread, media }: { body: string; thread: string; media?: MediaPorts }) {
  const { text, files } = split(body);
  if (!files.length) return body;
  return (
    <>
      {/* Marked as the text of the letter: the files set themselves apart from it. */}
      {text && <div data-text>{text}</div>}
      <Files files={files} thread={thread} media={media} />
    </>
  );
}
