// The one voice recorder of every composer: the work chat, the meeting and, handed over by the host through the
// contract, a small chat that is not this slice's own. Its button stands where that composer's send arrow does; while
// it records, a bar covers the field. No text is sent with a recording and nothing is transcribed.
import { useEffect, useRef, useState, useSyncExternalStore, type MouseEvent, type PointerEvent } from "react";
import { Mic, SendHorizontal } from "lucide-react";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { split, type MediaPorts } from "./attachments";
import { mediaCopy } from "./mediaCopy";
import { VoicePress, type PressView } from "./voicePress";
import type { VoiceState } from "./voice";
import { Files, useSeconds, useVoice } from "./WorkChatMedia";
import s from "./workChatMedia.module.css";

export { sendRecorded } from "./sendRecorded";

/** There is something to lose: the microphone is being asked for or records, or a recording is not sent yet. */
export const holds = (kind: VoiceState["kind"]) => kind === "asking" || kind === "recording" || kind === "recorded";

type Press = Pick<VoicePress, "down" | "move" | "up" | "interrupt" | "click" | "cancel" | "retry">;
type ControlsProps = {
  state: VoiceState;
  seconds: number;
  view: PressView;
  press: Press;
  disabled?: boolean;
};

/** What the recorder shows for its state; it only calls what it is given. */
export function VoiceControls({ state, seconds, view, press, disabled }: ControlsProps) {
  const t = useCopy(mediaCopy);
  // The arrow takes the microphone's picture once the finger is not what holds the recording.
  const arrow = state.kind === "recorded" || (state.kind === "recording" && view.locked);
  // A button disabled under the finger would never hear it let go, so only a button at rest is disabled.
  const off = view.busy || (disabled && state.kind !== "recording" && state.kind !== "asking");
  const down = (e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    press.down(e.clientX, e.clientY);
  };
  return (
    <span className={s.voice}>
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
      {view.hint && state.kind === "idle" && (
        <span className={s.bar} role="status">
          <small>{t.hold}</small>
        </span>
      )}
      <Bar state={state} seconds={seconds} view={view} press={press} />
      <Button
        variant="primary"
        className={s.mic}
        aria-label={arrow ? t.send : t.record}
        title={arrow ? t.send : t.record}
        disabled={off}
        onPointerDown={down}
        onPointerMove={(e: PointerEvent) => press.move(e.clientX, e.clientY)}
        onPointerUp={() => press.up()}
        onPointerCancel={() => press.interrupt()}
        onLostPointerCapture={() => press.interrupt()}
        onClick={(e: MouseEvent) => press.click(e.detail === 0)}
        onKeyDown={(e) => e.repeat && e.preventDefault()}
        onContextMenu={(e) => e.preventDefault()}
      >
        {arrow ? <SendHorizontal aria-hidden /> : <Mic aria-hidden />}
      </Button>
    </span>
  );
}

/** The line over the field: the time of a recording under way, or a finished one to listen to. */
function Bar({ state, seconds, view, press }: Omit<ControlsProps, "disabled">) {
  const t = useCopy(mediaCopy);
  if (state.kind === "recording")
    return (
      <span className={s.bar}>
        <i className={s.dot} aria-hidden />
        <small role="status">{t.recording(seconds)}</small>
        {view.locked ? (
          <Button variant="ghost" className={s.action} aria-label={t.cancelRecording} onClick={() => press.cancel()}>
            {t.cancel}
          </Button>
        ) : (
          <small className={s.slide}>{t.slideCancel}</small>
        )}
      </span>
    );
  if (state.kind !== "recorded") return null;
  return (
    <span className={s.bar}>
      <audio className={s.audio} src={state.url} controls aria-label={t.recording(state.seconds)} />
      <Button variant="ghost" className={s.action} aria-label={t.discard} disabled={view.busy} onClick={() => press.cancel()}>
        {t.delete}
      </Button>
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
  // The finger lets go after later renders: what is called then must be the newest.
  const latest = useRef({ onSend, onLost });
  latest.current = { onSend, onLost };
  const [press] = useState(
    () =>
      new VoicePress(voice, {
        send: (file) => latest.current.onSend(file),
        lost: (file) => latest.current.onLost?.(file),
        now: () => Date.now(),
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
  return <VoiceControls state={state} seconds={seconds} view={view} press={press} disabled={disabled} />;
}

/** One of your own lines: its text as it is, and the files its letter carries (a voice reply plays in place). */
export function FileBody({ body, thread, media }: { body: string; thread: string; media?: MediaPorts }) {
  const { text, files } = split(body);
  if (!files.length) return body;
  return (
    <>
      {text}
      <Files files={files} thread={thread} media={media} />
    </>
  );
}
