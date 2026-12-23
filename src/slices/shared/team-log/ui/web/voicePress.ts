// The microphone that stands in the send arrow's place (F08), apart from React: one press starts the recording, the
// next press of the same button sends it, and the bin or Esc throws it away. The same for a mouse, a finger and a key.
import { Listeners } from "./listeners";
import { sendRecorded } from "./sendRecorded";
import type { VoiceRecorder, VoiceState } from "./voice";

export type PressView = Readonly<{ busy: boolean }>;
type Recorder = Pick<VoiceRecorder, "state" | "subscribe" | "start" | "stop" | "discard">;
type Ports = {
  send: (file: File) => Promise<void>;
  /** A refused recording whose composer went away: it must not be lost with it. */
  lost?: (file: File) => void;
};

export class VoicePress {
  private current: PressView = { busy: false };
  private readonly listeners = new Listeners();
  /** The recording is to be sent as soon as the browser has made it. */
  private wanted = false;
  private refused?: File;
  private closed = false;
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
      if (this.refused && !this.sending.current) this.ports.lost?.(this.refused);
    };
  }

  click() {
    const { kind } = this.voice.state();
    if (kind === "recorded") void this.run();
    else if (kind === "recording") {
      this.wanted = true;
      this.voice.stop();
    } else if (kind !== "asking") void this.voice.start();
  }

  readonly retry = () => void this.voice.start();

  cancel() {
    this.wanted = false;
    this.refused = undefined;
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

  private set(next: PressView) {
    this.current = next;
    this.listeners.notify();
  }
}

/** Whether the microphone takes the arrow's place: there is nothing to send and a recording may be made here, or
    the recorder already holds something that must not be taken away. */
export function micInstead(c: { held: boolean; draft: string; files: number; can: boolean }) {
  return c.held || (c.can && !c.draft.trim() && !c.files);
}
