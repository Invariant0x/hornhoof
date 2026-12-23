// A voice message: the microphone is asked for only when the person presses Record, the device is
// released as soon as the recording stops (or the chat closes), and the recording can be listened
// to and thrown away before it becomes an ordinary file of the letter. No transcription here.

import { Listeners } from "./listeners";

export type VoiceState =
  | Readonly<{ kind: "idle" }>
  | Readonly<{ kind: "asking" }>
  | Readonly<{ kind: "recording"; since: number }>
  | Readonly<{ kind: "recorded"; file: File; url: string; seconds: number }>
  | Readonly<{ kind: "error"; code: "denied" | "no_microphone" | "unsupported" | "failed" }>;

type Recorder = {
  start: () => void;
  stop: () => void;
  readonly state: string;
  ondataavailable: ((e: BlobEvent) => void) | null;
  onstop: ((e: Event) => void) | null;
};

/** The part of a media stream the recorder itself uses: its tracks, to release the microphone. */
export type Stream = { getTracks(): readonly { stop(): void }[] };

/** What the browser gives (a MediaStream); tests pass stand-ins of the same narrow shape. */
export type VoiceDeps<S extends Stream = MediaStream> = {
  getUserMedia?: (c: { audio: true }) => Promise<S>;
  createRecorder?: (stream: S, mimeType: string) => Recorder;
  isTypeSupported?: (type: string) => boolean;
  createUrl: (blob: Blob) => string;
  revokeUrl: (url: string) => void;
  now: () => number;
};

/** A recording stops on its own after ten minutes. */
export const MAX_SECONDS = 600;
const TYPES = ["audio/webm;codecs=opus", "audio/webm", "audio/ogg;codecs=opus", "audio/mp4"];

/** The first container the browser records that the server accepts. */
export function pickType(supported: (type: string) => boolean) {
  return TYPES.find(supported);
}

/** voice-20261221-021500.webm: the name of a recording, from its start and its container. */
export function voiceName(at: Date, type: string) {
  const ext = type.startsWith("audio/ogg") ? "ogg" : type.startsWith("audio/mp4") ? "m4a" : "webm";
  const two = (n: number) => String(n).padStart(2, "0");
  const day = at.getFullYear() + two(at.getMonth() + 1) + two(at.getDate());
  return "voice-" + day + "-" + two(at.getHours()) + two(at.getMinutes()) + two(at.getSeconds()) + "." + ext;
}

function errorCode(e: unknown): "denied" | "no_microphone" | "failed" {
  const name = e instanceof Error || e instanceof DOMException ? e.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") return "denied";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "no_microphone";
  return "failed";
}

export class VoiceRecorder<S extends Stream = MediaStream> {
  private current: VoiceState = { kind: "idle" };
  private stream?: S;
  private recorder?: Recorder;
  private timer?: ReturnType<typeof setTimeout>;
  private closed = false;
  private readonly listeners = new Listeners();

  constructor(private readonly deps: VoiceDeps<S>) {}

  readonly subscribe = this.listeners.subscribe;

  readonly state = () => this.current;

  /** Asks for the microphone (only here, on the person's press) and starts recording. */
  async start() {
    if (this.current.kind === "asking" || this.current.kind === "recording") return;
    this.clear();
    const { getUserMedia, createRecorder, isTypeSupported } = this.deps;
    const type = isTypeSupported && pickType(isTypeSupported);
    if (!getUserMedia || !createRecorder || !type) return this.set({ kind: "error", code: "unsupported" });
    this.set({ kind: "asking" });
    try {
      const stream = await getUserMedia({ audio: true });
      // The person may have cancelled, or the chat closed, while the browser was asking.
      if (this.closed || this.state().kind !== "asking") return void this.release(stream);
      this.stream = stream;
      this.record(createRecorder(stream, type), type);
    } catch (e) {
      this.release();
      this.set({ kind: "error", code: errorCode(e) });
    }
  }

  stop() {
    if (this.recorder?.state === "recording") this.recorder.stop();
  }

  /** Throws the recording away (or cancels the one under way) and frees its address. */
  discard() {
    const recorder = this.recorder;
    this.recorder = undefined;
    if (recorder?.state === "recording") recorder.stop();
    this.release();
    this.clear();
    this.set({ kind: "idle" });
  }

  /** Hands the recording over as a file of the letter; the recorder is ready for the next one. */
  take(): File | undefined {
    const s = this.current;
    if (s.kind !== "recorded") return undefined;
    this.discard();
    return s.file;
  }

  /** The chat closed: the device and the address are released, nothing is reported any more. */
  dispose() {
    this.closed = true;
    this.listeners.clear();
    this.discard();
  }

  private record(recorder: Recorder, type: string) {
    const chunks: Blob[] = [];
    const since = this.deps.now();
    this.recorder = recorder;
    recorder.ondataavailable = (e) => {
      if (e.data.size) chunks.push(e.data);
    };
    recorder.onstop = () => {
      if (this.recorder !== recorder) return;
      this.recorder = undefined;
      this.release();
      const base = type.split(";")[0];
      if (base === undefined) return this.set({ kind: "error", code: "failed" });
      const file = new File(chunks, voiceName(new Date(since), base), { type: base });
      const seconds = Math.max(1, Math.round((this.deps.now() - since) / 1000));
      if (!file.size) return this.set({ kind: "error", code: "failed" });
      this.set({ kind: "recorded", file, url: this.deps.createUrl(file), seconds });
    };
    recorder.start();
    this.timer = setTimeout(() => this.stop(), MAX_SECONDS * 1000);
    this.set({ kind: "recording", since });
  }

  private release(stream = this.stream) {
    for (const track of stream?.getTracks() ?? []) track.stop();
    // A stream that came too late is only stopped: the time limit belongs to the recording under way.
    if (stream !== this.stream) return;
    clearTimeout(this.timer);
    this.timer = undefined;
    this.stream = undefined;
  }

  private clear() {
    if (this.current.kind === "recorded") this.deps.revokeUrl(this.current.url);
  }

  private set(next: VoiceState) {
    if (this.closed) return;
    this.current = next;
    this.listeners.notify();
  }
}

/** The browser's recorder, if this browser has one. */
export function browserVoice(): VoiceDeps {
  const devices = globalThis.navigator?.mediaDevices;
  const Recorder = globalThis.MediaRecorder;
  return {
    getUserMedia: devices?.getUserMedia ? (c) => devices.getUserMedia(c) : undefined,
    createRecorder: Recorder ? (stream, mimeType) => new Recorder(stream, { mimeType }) : undefined,
    isTypeSupported: Recorder ? (type) => Recorder.isTypeSupported(type) : undefined,
    createUrl: (blob) => URL.createObjectURL(blob),
    revokeUrl: (url) => URL.revokeObjectURL(url),
    now: () => Date.now(),
  };
}
