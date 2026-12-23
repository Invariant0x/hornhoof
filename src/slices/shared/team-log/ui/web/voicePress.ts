// The gestures of the microphone that stands in the send arrow's place (F08), apart from React: hold to record and
// release to send, slide left to throw away, slide up to lock. Nothing is sent that the person did not let go of or
// press the arrow for.
import { Listeners } from "./listeners";
import { sendRecorded } from "./sendRecorded";
import type { VoiceRecorder, VoiceState } from "./voice";

export const CANCEL_PX = 80;
export const LOCK_PX = 60;
/** A recording shorter than this was a tap: it is dropped and the person is told to hold. */
export const TAP_MS = 500;
const HINT_MS = 2000;

export type PressView = Readonly<{ locked: boolean; hint: boolean; busy: boolean }>;
type Recorder = Pick<VoiceRecorder, "state" | "subscribe" | "start" | "stop" | "discard">;
type Ports = {
  send: (file: File) => Promise<void>;
  now: () => number;
  /** A refused recording whose composer went away: it must not be lost with it. */
  lost?: (file: File) => void;
};

export class VoicePress {
  private current: PressView = { locked: false, hint: false, busy: false };
  private readonly listeners = new Listeners();
  /** Where the finger went down, while it still holds the recording. */
  private from?: Readonly<{ x: number; y: number }>;
  /** The recording is to be sent as soon as the browser has made it. */
  private wanted = false;
  /** The click the browser adds after a gesture that started a recording is not a press of the arrow. */
  private gesture = false;
  private refused?: File;
  private closed = false;
  private hinting?: ReturnType<typeof setTimeout>;
  private readonly sending = { current: false };

  constructor(
    private readonly voice: Recorder,
    private readonly ports: Ports,
  ) {}

  readonly subscribe = this.listeners.subscribe;

  readonly view = () => this.current;

  /** Follows the recorder; what it returns is for the composer going away. */
  connect() {
    this.closed = false;
    const off = this.voice.subscribe(this.changed);
    return () => {
      off();
      this.closed = true;
      clearTimeout(this.hinting);
      if (this.refused && !this.sending.current) this.ports.lost?.(this.refused);
    };
  }

  down(x: number, y: number) {
    const { kind } = this.voice.state();
    this.gesture = false;
    if (kind !== "idle" && kind !== "error") return;
    this.gesture = true;
    this.from = { x, y };
    this.begin(false);
  }

  move(x: number, y: number) {
    const from = this.from;
    if (!from) return;
    if (from.x - x >= CANCEL_PX) return this.cancel();
    if (from.y - y >= LOCK_PX) this.lock();
  }

  up() {
    if (!this.from) return;
    this.from = undefined;
    const state = this.voice.state();
    if (state.kind === "asking") return this.tooShort();
    if (state.kind !== "recording") return;
    if (this.ports.now() - state.since < TAP_MS) return this.tooShort();
    this.wanted = true;
    this.voice.stop();
  }

  /** The system took the gesture: the recording goes on without the finger, and nothing is sent or lost. */
  interrupt() {
    if (this.from) this.lock();
  }

  /** A click of the button: the arrow of a locked or finished recording, or the keyboard's way to start one. */
  click(keyboard: boolean) {
    const followsGesture = this.gesture && !keyboard;
    this.gesture = false;
    if (followsGesture) return;
    const { kind } = this.voice.state();
    if (kind === "recorded") void this.run();
    else if (kind === "recording" && this.current.locked) {
      this.wanted = true;
      this.voice.stop();
    } else if (keyboard && (kind === "idle" || kind === "error")) this.begin(true);
  }

  readonly retry = () => this.begin(true);

  cancel() {
    this.from = undefined;
    this.wanted = false;
    this.refused = undefined;
    this.voice.discard();
  }

  private begin(locked: boolean) {
    clearTimeout(this.hinting);
    this.set({ locked, hint: false });
    void this.voice.start();
  }

  private lock() {
    this.from = undefined;
    this.set({ locked: true });
  }

  private tooShort() {
    this.voice.discard();
    this.set({ hint: true });
    this.hinting = setTimeout(() => this.set({ hint: false }), HINT_MS);
  }

  private readonly changed = () => {
    const { kind }: VoiceState = this.voice.state();
    if (kind === "recorded" && this.wanted) {
      this.wanted = false;
      void this.run();
    } else if (kind === "idle" || kind === "error") {
      this.from = undefined;
      this.wanted = false;
      this.set({ locked: false });
    }
  };

  private async run() {
    const state = this.voice.state();
    if (this.sending.current || state.kind !== "recorded") return;
    this.set({ busy: true });
    const sent = await sendRecorded(this.voice, this.ports.send, this.sending);
    this.refused = sent ? undefined : state.file;
    if (this.refused && this.closed) this.ports.lost?.(this.refused);
    this.set({ busy: false });
  }

  private set(patch: Partial<PressView>) {
    this.current = { ...this.current, ...patch };
    this.listeners.notify();
  }
}

/** Whether the microphone takes the arrow's place: there is nothing to send and a recording may be made here, or
    the recorder already holds something that must not be taken away. */
export function micInstead(c: { held: boolean; draft: string; files: number; can: boolean }) {
  return c.held || (c.can && !c.draft.trim() && !c.files);
}
