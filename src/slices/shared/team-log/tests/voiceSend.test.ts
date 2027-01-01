// F08 · a recording goes from the work chat as a letter of its own: its file and nothing else, uploaded once however
// often the send is tried, under the rules of any send, into the thread it was recorded in.
import { expect, test, vi } from "vitest";
import { marker, type MediaPorts } from "../ui/web/attachments";
import { ChatStore, type ChatPorts } from "../ui/web/workChatState";
import { deferred } from "./deferred";

const flush = () => new Promise((r) => setTimeout(r, 0));
const done = { id: "a".repeat(32), name: "voice.webm", type: "audio/webm", size: 3 };
const recording = () => new File([new Uint8Array(3)], "voice.webm", { type: "audio/webm" });

async function rig(over: Partial<ChatPorts> = {}, media: Partial<MediaPorts> = {}) {
  const ports: MediaPorts = { upload: vi.fn(async () => done), remove: vi.fn(async () => undefined), url: () => "", ...media };
  const send = vi.fn<ChatPorts["send"]>(async () => ({ id: "l1", at: 1 }));
  const store = new ChatStore({ load: async () => [], send, paused: () => false, media: () => ports, ...over });
  store.open("direct:mira");
  await flush();
  return { store, media: ports, send };
}

test("the recording is a letter of its own: the draft and the chips stay where they are", async () => {
  const gate = deferred<typeof done>();
  const r = await rig({}, { upload: () => gate.promise });
  r.store.draft("direct:mira", "typed later");
  const going = r.store.sendVoice("direct:mira", recording());
  // A file added now belongs to the next letter.
  expect(r.store.canAttach("direct:mira")).toBe(true);
  r.store.draft("direct:mira", "typed during the upload");
  gate.resolve(done);
  await going;
  expect(r.send).toHaveBeenCalledWith("direct:mira", marker(done), [], expect.any(String));
  const t = r.store.thread("direct:mira");
  expect(t.draft).toBe("typed during the upload");
  expect(t.files).toEqual([]);
  expect(t.messages).toEqual([{ who: "me", body: marker(done), id: "l1", at: 1 }]);
});

test("the line is marked in the thread it was recorded in, though another one is open", async () => {
  const gate = deferred<{ id: string; at: number }>();
  const r = await rig({ send: () => gate.promise });
  const going = r.store.sendVoice("direct:mira", recording());
  r.store.open("direct:ada");
  await flush();
  gate.resolve({ id: "l1", at: 1 });
  await going;
  expect(r.store.thread("direct:mira").messages?.at(-1)).toMatchObject({ who: "me", id: "l1" });
  expect(r.store.thread("direct:ada").messages).toEqual([]);
});

test("a refused send takes the line back and rejects; the retry uploads nothing again and keeps the request id", async () => {
  let refuse = true;
  const r = await rig({
    send: vi.fn(async () => {
      if (refuse) throw new Error("no");
      return { id: "l1", at: 1 };
    }),
  });
  const file = recording();
  await expect(r.store.sendVoice("direct:mira", file)).rejects.toThrow("no");
  expect(r.store.thread("direct:mira").messages).toEqual([]);
  expect(r.store.thread("direct:mira").sending).toBe(false);
  refuse = false;
  await r.store.sendVoice("direct:mira", file);
  expect(r.media.upload).toHaveBeenCalledTimes(1);
  expect(r.store.thread("direct:mira").messages).toHaveLength(1);
});

test("a pause or a missing port: nothing is uploaded or sent", async () => {
  for (const r of [await rig({ paused: () => true }), await rig({ media: () => undefined })]) {
    await expect(r.store.sendVoice("direct:mira", recording())).rejects.toThrow();
    expect(r.media.upload).not.toHaveBeenCalled();
    expect(r.send).not.toHaveBeenCalled();
    expect(r.store.thread("direct:mira").sending).toBe(false);
  }
});

test("a refused recording whose recorder is gone comes back as a file of its thread", async () => {
  const r = await rig({ send: async () => Promise.reject(new Error("no")) });
  const file = recording();
  await expect(r.store.sendVoice("direct:mira", file)).rejects.toThrow();
  r.store.keepRecording("direct:mira", file);
  expect(r.store.thread("direct:mira").files).toMatchObject([{ state: "ready", file: done, name: "voice.webm" }]);
});

test("a recording that never arrived is loaded again when its recorder is gone", async () => {
  const upload = vi.fn<MediaPorts["upload"]>().mockRejectedValueOnce(new Error("offline")).mockResolvedValue(done);
  const r = await rig({}, { upload });
  const file = recording();
  await expect(r.store.sendVoice("direct:mira", file)).rejects.toThrow();
  r.store.keepRecording("direct:mira", file);
  await flush();
  expect(r.store.thread("direct:mira").files).toMatchObject([{ state: "ready", file: done }]);
});

test("a voice letter to a group frees the field with the POST and is shown once", async () => {
  const r = await rig({ load: async () => [], send: vi.fn(async () => ({ id: "g-01", at: 1 })) });
  r.store.open("group:crew");
  await flush();
  await r.store.sendVoice("group:crew", recording());
  expect(r.store.thread("group:crew")).toMatchObject({ sending: false, messages: [{ who: "me", body: marker(done), id: "g-01", at: 1 }] });
});

test("one's own recording stands in the talk before it has gone up, and a refused upload takes it back", async () => {
  const gate = deferred<typeof done>();
  const r = await rig({}, { upload: () => gate.promise });
  const going = r.store.sendVoice("direct:mira", recording());
  // No id yet, so the line has the clock.
  const standing = r.store.thread("direct:mira").messages;
  expect(standing).toEqual([expect.objectContaining({ who: "me", body: expect.stringContaining("voice.webm") })]);
  expect(standing?.[0]).not.toHaveProperty("id");
  gate.reject(new Error("no"));
  await expect(going).rejects.toThrow("no");
  expect(r.store.thread("direct:mira").messages).toEqual([]);
});
