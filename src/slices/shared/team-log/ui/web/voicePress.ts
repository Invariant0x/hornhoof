// The microphone that stands in the send arrow's place (F08), apart from React: it records while it is held and
// letting go sends; pulling away, the bin or Esc throws it away. The same for a mouse, a finger and a key.
import { Listeners } from "./listeners";
import { sendRecorded } from "./sendRecorded";
import { isRecording, type VoiceRecorder, type VoiceState } from "./voice";

/** `hint`: a press too short to record. `ended`: how the recording just left, for as long as it takes to show it. */
export type PressView = Readonly<{ busy: boolean; hint?: boolean; ended?: "sent" | "cancelled" }>;
type Recorder = Pick<VoiceRecorder, "state" | "subscribe" | "start" | "stop" | "discard">;
type Ports = {
  send: (file: File) => Promise<void>;
  /** An interrupted or refused recording whose composer went away: it must not be lost with it. */
  lost?: (file: File) => void;
  now?: () => number;
};

const SHORTEST_MS = 500;
const HINT_MS = 1800;
const ENDED_MS = 280;

export class VoicePress {
  private current: PressView = { busy: false };
  private readonly listeners = new Listeners();
  private holding = false;
  /** The recording is to be sent as soon as the browser has made it. */
  private wanted = false;
  private refused?: File;
  private closed = false;
  private fading?: ReturnType<typeof setTimeout>;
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
      clearTimeout(this.fading);
      const state = this.voice.state();
      const left = state.kind === "recorded" ? state.file : this.refused;
      if (left && !this.sending.current) this.ports.lost?.(left);
    };
  }

  down() {
    if (this.holding || this.current.busy) return;
    this.holding = true;
    this.flash({});
    const { kind } = this.voice.state();
    if (kind === "idle" || kind === "error") void this.voice.start();
  }

  up() {
    const state = this.letGo();
    if (state?.kind === "recorded") {
      this.flash({ ended: "sent" });
      void this.run();
    } else if (state && isRecording(state.kind)) {
      if (this.tooShort(state)) return this.drop();
      this.wanted = true;
      this.flash({ ended: "sent" });
      this.voice.stop();
    }
  }

  /** The hold was taken away (another window, a system gesture): nothing is sent, and what was said is kept. */
  interrupt() {
    const state = this.letGo();
    if (!state || !isRecording(state.kind)) return;
    if (this.tooShort(state)) this.drop();
    else this.voice.stop();
  }

  /** A press of Try again only asks for the microphone once more: recording takes a hold. */
  readonly retry = () =>
    void this.voice.start().then(() => {
      if (!this.holding && this.voice.state().kind === "recording") this.drop();
    });

  cancel() {
    this.holding = false;
    this.wanted = false;
    this.refused = undefined;
    if (this.voice.state().kind === "idle") return;
    this.flash({ ended: "cancelled" });
    this.voice.discard();
  }

  private letGo() {
    if (!this.holding) return;
    this.holding = false;
    return this.voice.state();
  }

  private tooShort(state: VoiceState) {
    const now = this.ports.now ?? Date.now;
    return state.kind !== "recording" || now() - state.since < SHORTEST_MS;
  }

  private drop() {
    this.flash({ hint: true });
    this.voice.discard();
  }

  private readonly changed = () => {
    const { kind }: VoiceState = this.voice.state();
    if (kind === "recorded" && this.wanted) {
      this.wanted = false;
      void this.run();
    } else if (kind === "idle" || kind === "error") this.wanted = false;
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

  /** Shows the hint or an ending for its short time. */
  private flash({ hint, ended }: Pick<PressView, "hint" | "ended">) {
    clearTimeout(this.fading);
    this.set({ hint, ended });
    if (!hint && !ended) return;
    this.fading = setTimeout(() => this.set({ hint: false, ended: undefined }), hint ? HINT_MS : ENDED_MS);
  }

  private set(next: Partial<PressView>) {
    this.current = { ...this.current, ...next };
    this.listeners.notify();
  }
}

/** Whether the microphone takes the arrow's place: there is nothing to send and a recording may be made here, or
    the recorder already holds something that must not be taken away. */
export function micInstead(c: { held: boolean; draft: string; files: number; can: boolean }) {
  return c.held || (c.can && !c.draft.trim() && !c.files);
}
