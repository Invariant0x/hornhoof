// The one voice recorder of every composer: the work chat, the meeting and, handed over by the host through the
// contract, a small chat that is not this slice's own. Its button stands where that composer's send arrow does; while
// it records, a row with the live wave covers the field. No text is sent with a recording and nothing is transcribed.
import { useEffect, useRef, useState, useSyncExternalStore, type MouseEvent } from "react";
import { Mic, SendHorizontal, Trash2 } from "lucide-react";
import { Button, CutFrame } from "#controls";
import { useCopy } from "#locale";
import { split, type MediaPorts } from "./attachments";
import { mediaCopy, mmss } from "./mediaCopy";
import { VoicePress, type PressView } from "./voicePress";
import type { VoiceState } from "./voice";
import { Wave } from "./Wave";
import { Files, useSeconds, useVoice } from "./WorkChatMedia";
import s from "./workChatMedia.module.css";

export { sendRecorded } from "./sendRecorded";

/** There is something to lose: the microphone is being asked for or records, or a recording is not sent yet. */
export const holds = (kind: VoiceState["kind"]) => kind === "asking" || kind === "recording" || kind === "recorded";

type Press = Pick<VoicePress, "click" | "cancel" | "retry">;
type ControlsProps = {
  state: VoiceState;
  seconds: number;
  view: PressView;
  press: Press;
  stream?: MediaStream;
  disabled?: boolean;
};

/** What the recorder shows for its state; it only calls what it is given. */
export function VoiceControls({ state, seconds, view, press, stream, disabled }: ControlsProps) {
  const t = useCopy(mediaCopy);
  const held = holds(state.kind);
  // While sending is closed, a recording under way can still be ended; a finished one waits.
  const off = view.busy || (disabled && state.kind !== "recording" && state.kind !== "asking");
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
      {held && (
        <CutFrame className={s.bar}>
          <i className={s.halo} aria-hidden />
          <Button
            variant="ghost"
            className={s.tool}
            aria-label={t.cancelRecording}
            title={t.cancelRecording}
            disabled={view.busy}
            onClick={() => press.cancel()}
          >
            <Trash2 aria-hidden />
          </Button>
          {state.kind !== "recorded" && <i className={s.dot} aria-hidden />}
          <small className={s.time} role="status" aria-label={t.recording(state.kind === "recorded" ? state.seconds : seconds)}>
            {mmss(state.kind === "recorded" ? state.seconds : seconds)}
          </small>
          <Wave stream={stream} />
        </CutFrame>
      )}
      <Button
        variant="primary"
        className={s.mic}
        aria-label={held ? t.send : t.record}
        title={held ? t.send : t.record}
        disabled={off}
        // The second click of a double click would send what has only just begun.
        onClick={(e: MouseEvent) => e.detail > 1 || press.click()}
        onKeyDown={(e) => e.repeat && e.preventDefault()}
      >
        {held ? <SendHorizontal aria-hidden /> : <Mic aria-hidden />}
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
  const live = state.kind === "asking" || state.kind === "recording";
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
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [live, press]);
  return <VoiceControls {...{ state, seconds, view, press, disabled }} stream={voice.live()} />;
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
