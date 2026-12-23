// A voice recorder with every device faked. The test passes vitest's `vi.fn` in: this helper is not a test file,
// so it must not import the test runner itself.
import { VoiceRecorder, type Stream, type VoiceDeps } from "../ui/web/voice";

type Spy = <F extends (...args: never[]) => unknown>(impl: F) => F;

type FakeRecorder = {
  state: string;
  ondataavailable: ((e: { data: Blob }) => void) | null;
  onstop: (() => void) | null;
  start: () => void;
  stop: () => void;
};

export function voiceRig(spy: Spy) {
  function fakeStream() {
    const track = { stop: spy(() => undefined) };
    const stream: Stream = { getTracks: () => [track] };
    return { stream, track };
  }

  function fakeRecorder() {
    const r: FakeRecorder = {
      state: "inactive",
      ondataavailable: null,
      onstop: null,
      start: spy(() => {
        r.state = "recording";
      }),
      stop: spy(() => {
        r.state = "inactive";
        r.ondataavailable?.({ data: new Blob(["sound"], { type: "audio/webm" }) });
        r.onstop?.();
      }),
    };
    return r;
  }

  function rig(over: Partial<VoiceDeps<Stream>> = {}) {
    const { stream, track } = fakeStream();
    const recorder = fakeRecorder();
    let t = Date.UTC(2026, 11, 21, 2, 15, 0);
    const deps: VoiceDeps<Stream> = {
      getUserMedia: spy(async () => stream),
      createRecorder: spy(() => recorder),
      isTypeSupported: (type) => type === "audio/webm;codecs=opus",
      createUrl: spy(() => "blob:voice"),
      revokeUrl: spy(() => undefined),
      now: () => t,
      ...over,
    };
    return { voice: new VoiceRecorder(deps), deps, recorder, track, tick: (ms: number) => (t += ms) };
  }

  return { fakeStream, rig };
}
