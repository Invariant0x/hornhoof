// F08 · the microphone in place of the arrow: it records while held, letting go sends, pulling away throws away, and
// nothing is sent that the person did not hold for.
import { afterEach, expect, test, vi } from "vitest";
import { VoicePress, micInstead } from "../ui/web/voicePress";
import { voiceRig } from "./voiceRig";

const { rig } = voiceRig(vi.fn);
const flush = () => vi.advanceTimersByTimeAsync(0);
afterEach(() => void vi.useRealTimers());

function pressed(send: (file: File) => Promise<void> = async () => undefined) {
  vi.useFakeTimers();
  const r = rig();
  const sent = vi.fn(send);
  const lost = vi.fn();
  const press = new VoicePress(r.voice, { send: sent, lost, now: r.deps.now });
  const close = press.connect();
  const kind = () => r.voice.state().kind;
  return { ...r, press, sent, lost, close, kind };
}

async function recording(send?: (file: File) => Promise<void>) {
  const p = pressed(send);
  p.press.down();
  await flush();
  expect(p.kind()).toBe("recording");
  p.tick(2000);
  return p;
}

test("holding records and letting go sends, once", async () => {
  const p = await recording();
  expect(p.sent).not.toHaveBeenCalled();
  p.press.up();
  p.press.up();
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
  expect(p.sent.mock.calls[0]?.[0].type).toBe("audio/webm");
  expect(p.kind()).toBe("idle");
  expect(p.track.stop).toHaveBeenCalled();
});

test("a short press records nothing and says to hold", async () => {
  const p = pressed();
  p.press.down();
  await flush();
  p.tick(300);
  p.press.up();
  await flush();
  expect(p.kind()).toBe("idle");
  expect(p.press.view().hint).toBe(true);
  expect(p.sent).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(2000);
  expect(p.press.view().hint).toBe(false);
});

test("let go while the microphone is still asked for: it is freed and nothing records", async () => {
  const p = pressed();
  p.press.down();
  expect(p.kind()).toBe("asking");
  p.press.up();
  await flush();
  expect(p.kind()).toBe("idle");
  expect(p.track.stop).toHaveBeenCalled();
  expect(p.recorder.start).not.toHaveBeenCalled();
  expect(p.sent).not.toHaveBeenCalled();
});

test("a cancelled recording is not sent, by letting go either, and the microphone is free", async () => {
  const p = await recording();
  p.press.cancel();
  p.press.up();
  await flush();
  expect(p.kind()).toBe("idle");
  expect(p.track.stop).toHaveBeenCalled();
  expect(p.sent).not.toHaveBeenCalled();
});

test("a hold taken away sends nothing and keeps the recording", async () => {
  const p = await recording();
  p.press.interrupt();
  await flush();
  expect(p.kind()).toBe("recorded");
  expect(p.sent).not.toHaveBeenCalled();
});

test("a recording that reached ten minutes is sent by letting go", async () => {
  const p = await recording();
  await vi.advanceTimersByTimeAsync(600_000);
  expect(p.kind()).toBe("recorded");
  expect(p.sent).not.toHaveBeenCalled();
  p.press.up();
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
});

test("a refused send keeps the recording; the next press sends the same file again", async () => {
  let refuse = true;
  const p = await recording(async () => {
    if (refuse) throw new Error("no");
  });
  p.press.up();
  await flush();
  expect(p.kind()).toBe("recorded");
  expect(p.press.view().busy).toBe(false);
  refuse = false;
  p.press.down();
  p.press.up();
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(2);
  expect(p.sent.mock.calls[1]?.[0]).toBe(p.sent.mock.calls[0]?.[0]);
  expect(p.kind()).toBe("idle");
});

test("a refused recording is handed back when the composer goes away; an unsent one is only dropped", async () => {
  const p = await recording(async () => Promise.reject(new Error("no")));
  p.press.up();
  await flush();
  p.close();
  expect(p.lost).toHaveBeenCalledWith(p.sent.mock.calls[0]?.[0]);
  const other = await recording();
  other.close();
  expect(other.lost).not.toHaveBeenCalled();
});

test("an interrupted recording is handed back when the composer goes away", async () => {
  const p = await recording();
  p.press.interrupt();
  await flush();
  p.close();
  expect(p.lost).toHaveBeenCalledTimes(1);
  expect(p.lost.mock.calls[0]?.[0]).toBeInstanceOf(File);
});

test("Try again asks for the microphone and records nothing", async () => {
  const p = pressed();
  p.press.retry();
  await flush();
  expect(p.kind()).toBe("idle");
  expect(p.track.stop).toHaveBeenCalled();
});

test("the microphone takes the arrow's place only with nothing to send, and stays while it holds something", () => {
  expect(micInstead({ held: false, draft: " \n", files: 0, can: true })).toBe(true);
  expect(micInstead({ held: false, draft: "hi", files: 0, can: true })).toBe(false);
  expect(micInstead({ held: false, draft: "", files: 1, can: true })).toBe(false);
  expect(micInstead({ held: false, draft: "", files: 0, can: false })).toBe(false);
  expect(micInstead({ held: true, draft: "hi", files: 1, can: false })).toBe(true);
});
