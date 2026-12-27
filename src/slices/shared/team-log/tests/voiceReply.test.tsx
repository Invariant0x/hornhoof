// F08.2 · the voice reply a small chat can place. One send at a time, a refusal keeps the recording, the microphone is
// freed on cancel and on dispose, and a line that carries a recording plays it in place.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { FileBody, VoiceReply } from "../ui/web";
import { holds } from "../ui/web/VoiceReply";
import { sendRecorded } from "../ui/web/sendRecorded";
import { marker, type MediaPorts } from "../ui/web/attachments";
import { voiceRig } from "./voiceRig";

const { rig } = voiceRig(vi.fn);

async function recorded() {
  const r = rig();
  await r.voice.start();
  r.tick(4000);
  r.voice.stop();
  expect(r.voice.state().kind).toBe("recorded");
  return r;
}

test("a recording is sent once and then gone; the microphone was already free", async () => {
  const r = await recorded();
  const sent: File[] = [];
  const done = await sendRecorded(r.voice, async (f) => void sent.push(f), { current: false });
  expect(done).toBe(true);
  expect(sent).toHaveLength(1);
  expect(sent[0]?.type).toBe("audio/webm");
  expect(r.voice.state().kind).toBe("idle");
  expect(r.track.stop).toHaveBeenCalled();
});

test("a second send while the first is under way sends nothing: one recording, one letter", async () => {
  const r = await recorded();
  const flag = { current: false };
  let finish: () => void = () => undefined;
  const onSend = vi.fn(() => new Promise<void>((resolve) => (finish = resolve)));
  const first = sendRecorded(r.voice, onSend, flag);
  expect(await sendRecorded(r.voice, onSend, flag)).toBe(false);
  expect(onSend).toHaveBeenCalledTimes(1);
  finish();
  expect(await first).toBe(true);
  expect(onSend).toHaveBeenCalledTimes(1);
});

test("a refused send keeps the recording for another try or for discarding", async () => {
  const r = await recorded();
  const flag = { current: false };
  expect(await sendRecorded(r.voice, async () => Promise.reject(new Error("no")), flag)).toBe(false);
  expect(r.voice.state().kind, "the recording was lost on a refusal").toBe("recorded");
  expect(flag.current).toBe(false);
  expect(await sendRecorded(r.voice, async () => undefined, flag)).toBe(true);
  expect(r.voice.state().kind).toBe("idle");
});

test("there is nothing to send before a recording exists", async () => {
  const r = rig();
  const onSend = vi.fn(async () => undefined);
  expect(await sendRecorded(r.voice, onSend, { current: false })).toBe(false);
  await r.voice.start();
  expect(await sendRecorded(r.voice, onSend, { current: false })).toBe(false);
  expect(onSend).not.toHaveBeenCalled();
});

test("cancelling a recording under way and closing the chat both free the microphone", async () => {
  const cancelled = rig();
  await cancelled.voice.start();
  cancelled.voice.discard();
  expect(cancelled.track.stop).toHaveBeenCalled();
  expect(cancelled.voice.state().kind).toBe("idle");
  const closed = rig();
  await closed.voice.start();
  closed.voice.dispose();
  expect(closed.track.stop).toHaveBeenCalled();
});

test("the recorder holds something from the request for the microphone until the recording is sent or gone", async () => {
  expect((["asking", "recording", "recorded"] as const).map(holds)).toEqual([true, true, true]);
  expect((["idle", "error"] as const).map(holds)).toEqual([false, false]);
  const r = await recorded();
  await sendRecorded(r.voice, async () => Promise.reject(new Error("no")), { current: false });
  expect(holds(r.voice.state().kind), "a refused recording is still held").toBe(true);
  r.voice.discard();
  expect(holds(r.voice.state().kind)).toBe(false);
});

test("the reply starts as a microphone button and shows no recording", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <VoiceReply onSend={async () => undefined} />
    </LocaleProvider>,
  );
  expect(html).toMatch(/<button[^>]*aria-label="Record/);
  expect(html).not.toContain("<audio");
});

const media: MediaPorts = {
  upload: async () => {
    throw new Error("unused");
  },
  remove: async () => undefined,
  url: (thread, id) => "/api/shared/message-media/" + thread + "/media/" + id,
  maxBytes: 1,
};
const file = { id: "a".repeat(32), name: "voice-20261221-021500.webm", type: "audio/webm", size: 2048 };
const show = (body: string) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <div>
        <FileBody body={body} thread="direct:mira" media={media} />
      </div>
    </LocaleProvider>,
  );

test("a line that holds a recording plays it and never shows the marker", () => {
  const out = show(marker(file));
  expect(out).toContain("<audio");
  expect(out).toContain('src="/api/shared/message-media/direct:mira/media/' + file.id + '"');
  expect(out).not.toContain("hh-file");
});

test("a plain line is set as in the Communications centre, with no files", () => {
  expect(show("**hello**")).toContain("<strong>hello</strong>");
  expect(show("**hello**")).not.toContain("<audio");
});
