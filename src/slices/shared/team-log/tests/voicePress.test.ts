// F08 · the microphone in place of the arrow: hold records and releasing sends, a slide to the left throws away, a
// slide up locks the recording, a short press only says to hold, and nothing is sent that the person did not release.
import { afterEach, expect, test, vi } from "vitest";
import { VoicePress, micInstead } from "../ui/web/voicePress";
import { voiceRig } from "./voiceRig";

const { rig, fakeStream } = voiceRig(vi.fn);
const flush = () => vi.advanceTimersByTimeAsync(0);
afterEach(() => void vi.useRealTimers());

function pressed(send: (file: File) => Promise<void> = async () => undefined, over: Parameters<typeof rig>[0] = {}) {
  vi.useFakeTimers();
  const r = rig(over);
  const sent = vi.fn(send);
  const lost = vi.fn();
  const press = new VoicePress(r.voice, { send: sent, lost, now: r.deps.now });
  const close = press.connect();
  const kind = () => r.voice.state().kind;
  return { ...r, press, sent, lost, close, kind };
}

async function held(send?: (file: File) => Promise<void>) {
  const p = pressed(send);
  p.press.down(200, 500);
  await flush();
  expect(p.kind()).toBe("recording");
  p.tick(2000);
  return p;
}

/** The recording is gone, the device is free and no letter went. */
async function nothingWent(p: ReturnType<typeof pressed>, track: { stop: () => void }) {
  await flush();
  expect(p.kind()).toBe("idle");
  expect(track.stop).toHaveBeenCalled();
  expect(p.sent).not.toHaveBeenCalled();
}

test("releasing after a hold stops the recording and sends it, once", async () => {
  const p = await held();
  p.press.up();
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
  expect(p.sent.mock.calls[0]?.[0].type).toBe("audio/webm");
  expect(p.kind()).toBe("idle");
  expect(p.track.stop).toHaveBeenCalled();
  p.press.click(false); // the click the browser adds after the release
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
});

test("a short press sends nothing and says to hold, briefly", async () => {
  const p = pressed();
  p.press.down(200, 500);
  await flush();
  p.tick(300);
  p.press.up();
  await flush();
  expect(p.sent).not.toHaveBeenCalled();
  expect(p.kind()).toBe("idle");
  expect(p.press.view().hint).toBe(true);
  await vi.advanceTimersByTimeAsync(3000);
  expect(p.press.view().hint).toBe(false);
});

test("released while the microphone is still asked for: cancelled, the device is freed, nothing goes", async () => {
  let grant: (s: ReturnType<typeof fakeStream>["stream"]) => void = () => undefined;
  const device = fakeStream();
  const p = pressed(undefined, { getUserMedia: () => new Promise((resolve) => (grant = resolve)) });
  p.press.down(200, 500);
  expect(p.kind()).toBe("asking");
  p.press.up();
  grant(device.stream);
  await nothingWent(p, device.track);
});

test("a slide to the left throws the recording away: no file, the microphone is freed", async () => {
  const p = await held();
  p.press.move(150, 500);
  expect(p.kind(), "50 px is not yet a cancel").toBe("recording");
  p.press.move(120, 500);
  p.press.up();
  await nothingWent(p, p.track);
});

test("a slide up locks: the finger may go, and only the arrow sends", async () => {
  const p = await held();
  p.press.move(200, 440);
  expect(p.press.view().locked).toBe(true);
  p.press.up();
  p.press.click(false);
  await flush();
  expect(p.kind()).toBe("recording");
  expect(p.sent).not.toHaveBeenCalled();
  p.press.down(200, 500);
  p.press.up();
  p.press.click(false);
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
  expect(p.kind()).toBe("idle");
  expect(p.press.view().locked).toBe(false);
});

test("a gesture the system takes over locks the recording instead of sending or losing it", async () => {
  const p = await held();
  p.press.interrupt();
  p.press.up();
  await flush();
  expect(p.press.view().locked).toBe(true);
  expect(p.kind()).toBe("recording");
  expect(p.sent).not.toHaveBeenCalled();
});

test("from the keyboard the recording starts locked, and the next press of the button sends it", async () => {
  const p = pressed();
  p.press.click(true);
  await flush();
  expect(p.press.view().locked).toBe(true);
  p.tick(2000);
  p.press.click(true);
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
});

test("a recording that reached ten minutes waits: letting go does not send it", async () => {
  const p = await held();
  await vi.advanceTimersByTimeAsync(600_000);
  expect(p.kind()).toBe("recorded");
  p.press.up();
  await flush();
  expect(p.sent).not.toHaveBeenCalled();
  p.press.down(200, 500);
  p.press.click(false);
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(1);
});

test("a refused send keeps the recording; the arrow sends the same file again", async () => {
  let refuse = true;
  const p = await held(async () => {
    if (refuse) throw new Error("no");
  });
  p.press.up();
  await flush();
  expect(p.kind()).toBe("recorded");
  expect(p.press.view().busy).toBe(false);
  refuse = false;
  p.press.down(200, 500);
  p.press.click(false);
  await flush();
  expect(p.sent).toHaveBeenCalledTimes(2);
  expect(p.sent.mock.calls[1]?.[0]).toBe(p.sent.mock.calls[0]?.[0]);
  expect(p.kind()).toBe("idle");
});

test("a refused recording is handed back when the composer goes away; an unsent one is only dropped", async () => {
  const p = await held(async () => Promise.reject(new Error("no")));
  p.press.up();
  await flush();
  p.close();
  expect(p.lost).toHaveBeenCalledWith(p.sent.mock.calls[0]?.[0]);
  const other = await held();
  other.close();
  expect(other.lost).not.toHaveBeenCalled();
});

test("the microphone takes the arrow's place only with nothing to send, and stays while it holds something", () => {
  expect(micInstead({ held: false, draft: " \n", files: 0, can: true })).toBe(true);
  expect(micInstead({ held: false, draft: "hi", files: 0, can: true })).toBe(false);
  expect(micInstead({ held: false, draft: "", files: 1, can: true })).toBe(false);
  expect(micInstead({ held: false, draft: "", files: 0, can: false })).toBe(false);
  expect(micInstead({ held: true, draft: "hi", files: 1, can: false })).toBe(true);
});
