import { afterEach, expect, test, vi } from "vitest";
import { MAX_SECONDS, pickType, voiceName, type Stream } from "../ui/web/voice";
import { deferred } from "./deferred";
import { voiceRig } from "./voiceRig";

const { fakeStream, rig } = voiceRig(vi.fn);

afterEach(() => vi.useRealTimers());

test("the microphone is asked for only on Record, and released as soon as the recording stops", async () => {
  const r = rig();
  expect(r.deps.getUserMedia).not.toHaveBeenCalled();
  await r.voice.start();
  expect(r.deps.getUserMedia).toHaveBeenCalledWith({ audio: true });
  expect(r.voice.state().kind).toBe("recording");
  r.tick(4200);
  r.voice.stop();
  expect(r.track.stop).toHaveBeenCalled();
  const s = r.voice.state();
  expect(s).toMatchObject({ kind: "recorded", url: "blob:voice", seconds: 4 });
  if (s.kind !== "recorded") return;
  expect(s.file.type).toBe("audio/webm");
  expect(s.file.name).toMatch(/^voice-\d{8}-\d{6}\.webm$/);
});

test("a recording is listened to before it is taken; taking or discarding it frees its address", async () => {
  const r = rig();
  await r.voice.start();
  r.voice.stop();
  const file = r.voice.take();
  expect(file?.size).toBeGreaterThan(0);
  expect(r.deps.revokeUrl).toHaveBeenCalledWith("blob:voice");
  expect(r.voice.state().kind).toBe("idle");
  await r.voice.start();
  r.voice.stop();
  r.voice.discard();
  expect(r.deps.revokeUrl).toHaveBeenCalledTimes(2);
  expect(r.voice.take()).toBeUndefined();
});

test("a refused microphone, a missing one and a browser without a recorder each say so", async () => {
  const denied = rig({ getUserMedia: vi.fn(async () => Promise.reject(new DOMException("no", "NotAllowedError"))) });
  await denied.voice.start();
  expect(denied.voice.state()).toEqual({ kind: "error", code: "denied" });
  const none = rig({ getUserMedia: vi.fn(async () => Promise.reject(new DOMException("no", "NotFoundError"))) });
  await none.voice.start();
  expect(none.voice.state()).toEqual({ kind: "error", code: "no_microphone" });
  const old = rig({ createRecorder: undefined });
  await old.voice.start();
  expect(old.voice.state()).toEqual({ kind: "error", code: "unsupported" });
  expect(old.deps.getUserMedia).not.toHaveBeenCalled();
});

test("closing the chat while recording releases the microphone and reports nothing more", async () => {
  const r = rig();
  const listener = vi.fn();
  r.voice.subscribe(listener);
  await r.voice.start();
  listener.mockClear();
  r.voice.dispose();
  expect(r.track.stop).toHaveBeenCalled();
  expect(listener).not.toHaveBeenCalled();
});

test("a microphone granted after the person cancelled is released at once", async () => {
  const grant = deferred<Stream>();
  const { stream, track } = fakeStream();
  const r = rig({ getUserMedia: vi.fn(() => grant.promise) });
  const asking = r.voice.start();
  expect(r.voice.state().kind).toBe("asking");
  r.voice.discard();
  grant.resolve(stream);
  await asking;
  expect(track.stop).toHaveBeenCalled();
  expect(r.deps.createRecorder).not.toHaveBeenCalled();
  expect(r.voice.state().kind).toBe("idle");
});

test("a recording stops on its own at the time limit", async () => {
  vi.useFakeTimers();
  const r = rig();
  await r.voice.start();
  vi.advanceTimersByTime(MAX_SECONDS * 1000);
  expect(r.recorder.stop).toHaveBeenCalled();
  expect(r.voice.state().kind).toBe("recorded");
});

test("the container is the first one the browser records that the server takes, and names the file", () => {
  expect(pickType((t) => t.startsWith("audio/ogg"))).toBe("audio/ogg;codecs=opus");
  expect(pickType(() => false)).toBeUndefined();
  const at = new Date(2026, 11, 21, 2, 5, 9);
  expect(voiceName(at, "audio/mp4")).toBe("voice-20261221-020509.m4a");
  expect(voiceName(at, "audio/ogg")).toBe("voice-20261221-020509.ogg");
});

test("a second request granted late does not take the time limit from the recording under way", async () => {
  vi.useFakeTimers();
  const grants: ((s: Stream) => void)[] = [];
  const r = rig({ getUserMedia: () => new Promise<Stream>((resolve) => grants.push(resolve)) });
  void r.voice.start();
  r.voice.discard();
  void r.voice.start();
  grants[0]?.(fakeStream().stream);
  await vi.advanceTimersByTimeAsync(0);
  grants[1]?.(fakeStream().stream);
  await vi.advanceTimersByTimeAsync(0);
  expect(r.voice.state().kind).toBe("recording");
  await vi.advanceTimersByTimeAsync(MAX_SECONDS * 1000);
  expect(r.voice.state().kind).toBe("recorded");
});
