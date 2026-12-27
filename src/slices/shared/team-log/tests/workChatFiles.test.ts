import { expect, test, vi } from "vitest";
import { marker, type MediaFile, type MediaPorts } from "../ui/web/attachments";
import { ChatStore, type ChatPorts, type Line } from "../ui/web/workChatState";
import { deferred } from "./deferred";


const flush = () => new Promise((r) => setTimeout(r, 0));

/** The value, or a failed test when it is missing. */
function present<T>(value: T | undefined): T {
  if (value === undefined) throw new Error("expected a value, got undefined");
  return value;
}
const ref = (n: number, over: Partial<MediaFile> = {}): MediaFile => ({ id: String(n).repeat(32), name: "f" + n + ".png", type: "image/png", size: 3, ...over });
const file = (name = "cat.png", size = 3) => new File([new Uint8Array(size)], name, { type: "image/png" });
const refused = (code: string) => Object.assign(new Error(code), { code });

function rig(media: Partial<MediaPorts> = {}, over: Partial<ChatPorts> = {}) {
  let paused = false;
  let n = 0;
  const ports: MediaPorts = {
    upload: vi.fn(async () => ref(++n)),
    remove: vi.fn(async () => undefined),
    url: (thread, id) => "/m/" + thread + "/" + id,
    maxBytes: 10,
    ...media,
  };
  const chat: ChatPorts = {
    load: vi.fn(async (): Promise<Line[]> => []),
    send: vi.fn(async (): Promise<Line[]> => [{ who: "mira", body: "got it" }]),
    paused: () => paused,
    media: () => ports,
    ...over,
  };
  const store = new ChatStore(chat);
  return { store, media: ports, chat, pause: (v: boolean) => (paused = v) };
}

async function opened(r: ReturnType<typeof rig>, id = "direct:mira") {
  r.store.open(id);
  await flush();
  return id;
}

test("a file goes with the letter as a trailing marker after the text, and the composer is empty after the send", async () => {
  const r = rig();
  const id = await opened(r);
  await r.store.attach(id, file());
  r.store.draft(id, "look");
  expect(r.media.upload).toHaveBeenCalledWith(id, expect.any(File), expect.any(AbortSignal));
  expect(await r.store.send(id)).toBe(true);
  expect(r.chat.send).toHaveBeenCalledWith(id, "look\n" + marker(ref(1)), [], expect.any(String), expect.any(Function));
  expect(r.store.thread(id).files).toEqual([]);
  expect(r.store.thread(id).messages?.[0]).toEqual({ who: "me", body: "look\n" + marker(ref(1)), at: expect.any(Number) });
});

test("a letter of files only, without text, can be sent", async () => {
  const r = rig();
  const id = await opened(r);
  await r.store.attach(id, file());
  expect(r.store.canSend(id)).toBe(true);
  await r.store.send(id);
  expect(r.chat.send).toHaveBeenCalledWith(id, marker(ref(1)), [], expect.any(String), expect.any(Function));
});

test("while a file is uploading, or after it was refused, nothing is sent; removing the refused one allows it", async () => {
  const wait = deferred<MediaFile>();
  const r = rig({ upload: vi.fn(() => wait.promise) });
  const id = await opened(r);
  r.store.draft(id, "text");
  const uploading = r.store.attach(id, file());
  expect(r.store.thread(id).files[0]?.state).toBe("uploading");
  expect(r.store.canSend(id)).toBe(false);
  wait.reject(refused("quota_exceeded"));
  await uploading;
  const failed = present(r.store.thread(id).files[0]);
  expect(failed).toMatchObject({ state: "failed", error: "quota_exceeded" });
  expect(r.store.canSend(id)).toBe(false);
  r.store.detach(id, failed.key);
  expect(r.store.canSend(id)).toBe(true);
  expect(r.media.remove).not.toHaveBeenCalled();
});

test("a file over the server's limit is refused without being sent", async () => {
  const r = rig();
  const id = await opened(r);
  await r.store.attach(id, file("big.png", 11));
  expect(r.media.upload).not.toHaveBeenCalled();
  expect(r.store.thread(id).files[0]).toMatchObject({ state: "failed", error: "media_too_large", name: "big.png" });
});

test("taking out a file cancels its upload, and a draft that still arrives is removed from the server", async () => {
  const wait = deferred<MediaFile>();
  let signal: AbortSignal | undefined;
  const r = rig({
    upload: vi.fn((_t: string, _f: File, s?: AbortSignal) => {
      signal = s;
      return wait.promise;
    }),
  });
  const id = await opened(r);
  const uploading = r.store.attach(id, file());
  r.store.detach(id, present(r.store.thread(id).files[0]).key);
  expect(signal?.aborted).toBe(true);
  wait.resolve(ref(7));
  await uploading;
  expect(r.store.thread(id).files).toEqual([]);
  expect(r.media.remove).toHaveBeenCalledWith(id, ref(7).id);
});

test("taking out an uploaded file removes its draft on the server", async () => {
  const r = rig();
  const id = await opened(r);
  await r.store.attach(id, file());
  r.store.detach(id, present(r.store.thread(id).files[0]).key);
  expect(r.media.remove).toHaveBeenCalledWith(id, ref(1).id);
});

test("a failed send gives back the text and the files, with the server's code", async () => {
  const r = rig({}, { send: vi.fn(async () => Promise.reject(refused("size_mismatch"))) });
  const id = await opened(r);
  await r.store.attach(id, file());
  r.store.draft(id, "look");
  expect(await r.store.send(id)).toBe(false);
  const t = r.store.thread(id);
  expect(t.draft).toBe("look");
  expect(t.files.map((f) => f.file)).toEqual([ref(1)]);
  expect(t).toMatchObject({ error: "send", code: "size_mismatch", messages: [] });
});

test("files are offered in a direct dialog, a department group and a meeting, with the host's ports, outside a pause and up to four", async () => {
  const r = rig();
  const id = await opened(r);
  expect(r.store.canAttach("group:ops")).toBe(true);
  expect(r.store.canAttach("meeting:project")).toBe(true);
  expect(r.store.canAttach("meeting:task/a")).toBe(true);
  expect(r.store.canAttach("mira")).toBe(false);
  expect(r.store.canAttach("other:x")).toBe(false);
  for (const key of [id, "group:ops", "meeting:project"]) expect(rig({}, { media: undefined }).store.canAttach(key)).toBe(false);
  r.pause(true);
  for (const key of [id, "group:ops", "meeting:project"]) expect(r.store.canAttach(key)).toBe(false);
  r.pause(false);
  for (let i = 0; i < 4; i += 1) await r.store.attach(id, file());
  expect(r.store.canAttach(id)).toBe(false);
  await r.store.attach(id, file());
  expect(r.media.upload).toHaveBeenCalledTimes(4);
});

test("a department group takes files as drafts of its own thread and sends them as marker lines, like a direct dialog", async () => {
  const r = rig();
  const id = await opened(r, "group:ops");
  await r.store.attach(id, file());
  r.store.draft(id, "to all");
  expect(r.media.upload).toHaveBeenCalledWith("group:ops", expect.any(File), expect.any(AbortSignal));
  expect(await r.store.send(id)).toBe(true);
  expect(r.chat.send).toHaveBeenCalledWith("group:ops", "to all\n" + marker(ref(1)), [], expect.any(String), expect.any(Function));
  expect(r.store.thread(id).files).toEqual([]);
});

test("a failed send to a group gives its files back, and what is attached in one thread is in no other", async () => {
  const r = rig({}, { send: vi.fn(async () => Promise.reject(refused("attachments_not_allowed"))) });
  const group = await opened(r, "group:ops");
  const other = await opened(r, "group:dev");
  const direct = await opened(r, "direct:mira");
  await r.store.attach(group, file());
  expect(r.store.thread(other).files).toEqual([]);
  expect(r.store.thread(direct).files).toEqual([]);
  expect(await r.store.send(group)).toBe(false);
  expect(r.store.thread(group).files.map((f) => f.file)).toEqual([ref(1)]);
  expect(r.store.thread(group)).toMatchObject({ error: "send", code: "attachments_not_allowed" });
  expect(r.store.thread(other).files).toEqual([]);
});

test("files of a refused letter come back beside those added meanwhile; over the limit, sending waits for a removal", async () => {
  const no = deferred<Line[]>();
  const r = rig({}, { send: () => no.promise });
  const id = await opened(r);
  await r.store.attach(id, file());
  const sending = r.store.send(id);
  for (let i = 0; i < 4; i++) await r.store.attach(id, file());
  no.reject(refused("busy"));
  await sending;
  expect(r.store.thread(id).files).toHaveLength(5);
  expect(r.store.canSend(id)).toBe(false);
  r.store.detach(id, present(r.store.thread(id).files[4]).key);
  expect(r.store.canSend(id)).toBe(true);
});
