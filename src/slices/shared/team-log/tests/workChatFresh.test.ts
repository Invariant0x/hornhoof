import { expect, test, vi } from "vitest";
import { ReadMarks } from "../ui/web/readMarks";
import { ChatStore, type ChatPorts, type Line } from "../ui/web/workChatState";
import type { WorkChatProps } from "../ui/web";
import { deferred } from "./deferred";

// READ: the host passes `fresh`, the id of the newest line of the open direct dialog from its one
// summary. A reply that came after the dialog was loaded is fetched, once per new id; a dialog that
// was left and opened again is loaded anew, so no stale tail is ever shown.

const flush = () => new Promise((r) => setTimeout(r, 0));
const mine = (id: string): Line => ({ who: "me", body: "question", id, at: Number(id.slice(1)) });
const reply = (id: string): Line => ({ who: "mira", body: "answer " + id, id, at: Number(id.slice(1)) });
const ids = (store: ChatStore, key: string) => store.thread(key).messages?.map((m) => m.id);
const KEY = "direct:mira";

/** The server's conversation; tests append to it as letters arrive. */
function rig(server: Line[], over: Partial<ChatPorts> = {}) {
  const ports: ChatPorts = {
    load: vi.fn(async () => [...server]),
    send: vi.fn(async () => ({ id: "L9", at: 9 })),
    paused: () => false,
    ...over,
  };
  return { store: new ChatStore(ports), ports };
}

test("the host passes the newest line id of the open dialog as an optional prop", () => {
  const fresh: WorkChatProps["fresh"] = "L2";
  const none: WorkChatProps["fresh"] = undefined;
  expect([fresh, none]).toEqual(["L2", undefined]);
});

test("a new reply in the open dialog is shown: one load on its new id, none again on the same id", async () => {
  const server = [mine("L1"), reply("L1")];
  const { store, ports } = rig(server);
  store.open(KEY);
  await flush();
  server.push(reply("L2"));
  store.fresh(KEY, "L2");
  await flush();
  expect(ids(store, KEY)).toEqual(["L1", "L1", "L2"]);
  store.fresh(KEY, "L2");
  store.fresh(KEY, "L2");
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(2);
});

test("a saved question and its later reply share a letter id, so the question alone does not satisfy fresh", async () => {
  const server = [mine("L1")];
  const { store, ports } = rig(server);
  store.open(KEY);
  await flush();
  server.push(reply("L1"));
  store.fresh(KEY, "L1");
  await flush();
  expect(store.thread(KEY).messages).toEqual(server);
  expect(ports.send).not.toHaveBeenCalled();
});

test("returning from the bridge re-reads the same dialog, including an empty history, without losing its draft", async () => {
  const server = [mine("L1")];
  const { store, ports } = rig(server);
  store.open(KEY, "1:1");
  await flush();
  store.draft(KEY, "still typing");
  store.open(undefined);
  expect(store.isOpen(KEY)).toBe(false);
  server.push(mine("L2"));
  store.open(KEY, "1:1");
  expect(store.isOpen(KEY)).toBe(true);
  await flush();
  expect(ids(store, KEY)).toEqual(["L1", "L2"]);
  vi.mocked(ports.load).mockRejectedValueOnce(new Error("offline"));
  store.open(KEY, "1:2");
  await flush();
  expect(ids(store, KEY)).toEqual(["L1", "L2"]);
  server.length = 0;
  store.open(KEY, "1:3");
  await flush();
  expect(store.thread(KEY)).toMatchObject({ messages: [], draft: "still typing" });
  expect(ports.send).not.toHaveBeenCalled();
});

test("an id already among the loaded lines, or no id, loads nothing", async () => {
  const { store, ports } = rig([mine("L1"), reply("L1")]);
  store.open(KEY);
  await flush();
  store.fresh(KEY, "L1");
  store.fresh(KEY, undefined);
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(1);
});

test("an id the server does not have yet is asked for once, not in a loop; the next new id is asked again", async () => {
  const { store, ports } = rig([mine("L1"), reply("L1")]);
  store.open(KEY);
  await flush();
  store.fresh(KEY, "L2");
  await flush();
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(2);
  store.fresh(KEY, "L3");
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(3);
});

test("a fresh id during the first load waits for it: no second load when the answer has it", async () => {
  const { store, ports } = rig([mine("L1"), reply("L1")]);
  store.open(KEY);
  store.fresh(KEY, "L1");
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(1);
  expect(ids(store, KEY)).toEqual(["L1", "L1"]);
});

test("a fresh id during the first load that the answer lacks is loaded once after it", async () => {
  const first = deferred<Line[]>();
  const load = vi
    .fn<ChatPorts["load"]>()
    .mockImplementationOnce(() => first.promise)
    .mockImplementation(async () => [mine("L1"), reply("L1"), reply("L2")]);
  const { store } = rig([], { load });
  store.open(KEY);
  store.fresh(KEY, "L2");
  first.resolve([mine("L1"), reply("L1")]);
  await flush();
  await flush();
  expect(load).toHaveBeenCalledTimes(2);
  expect(ids(store, KEY)).toEqual(["L1", "L1", "L2"]);
});

test("a fresh id while a send is in flight waits for it, then loads once", async () => {
  const answer = deferred<{ id: string; at: number }>();
  const send = vi.fn<ChatPorts["send"]>(() => answer.promise);
  const server = [mine("L1"), reply("L1")];
  const { store, ports } = rig(server, { send });
  store.open(KEY);
  await flush();
  store.draft(KEY, "q2");
  const sent = store.send(KEY);
  store.fresh(KEY, "L2");
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(1);
  server.push(mine("L2"), reply("L2"));
  answer.resolve({ id: "L2", at: 2 });
  await sent;
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(2);
  expect(store.thread(KEY).messages?.at(-1)).toEqual(reply("L2"));
});

test("a dialog that was left and opened again is loaded anew with its draft kept; staying on it loads nothing", async () => {
  const server = [mine("L1"), reply("L1")];
  const { store, ports } = rig(server);
  store.open(KEY);
  await flush();
  store.open(KEY);
  store.draft(KEY, "half typed");
  store.open("direct:ada");
  await flush();
  server.push(reply("L2"));
  store.open(KEY);
  expect(store.thread(KEY).messages).toBeUndefined();
  await flush();
  expect(ids(store, KEY)).toEqual(["L1", "L1", "L2"]);
  expect(store.thread(KEY).draft).toBe("half typed");
  expect(ports.load).toHaveBeenCalledTimes(3);
});

test("a reload marks nothing: the read mark still follows only what was shown, up to its last agent reply", async () => {
  const report = vi.fn();
  const marks = new ReadMarks(report);
  const server = [mine("L1"), reply("L1")];
  const { store } = rig(server);
  store.open(KEY);
  await flush();
  marks.shown(KEY, store.thread(KEY).messages ?? []);
  expect(report).toHaveBeenLastCalledWith("mira", 1);
  server.push(mine("L2"), reply("L2"));
  store.fresh(KEY, "L2");
  await flush();
  expect(report).toHaveBeenCalledTimes(1);
  const visible = (store.thread(KEY).messages ?? []).slice(0, 3);
  marks.shown(KEY, visible);
  expect(report).toHaveBeenCalledTimes(1);
  marks.shown(KEY, store.thread(KEY).messages ?? []);
  expect(report).toHaveBeenLastCalledWith("mira", 2);
  expect(report).toHaveBeenCalledTimes(2);
});

test("an unread answer told by its number alone loads once, and again after it was read and another came", async () => {
  const { store, ports } = rig([mine("L1")]);
  store.open(KEY);
  await flush();
  for (const fresh of ["unread:1", "unread:1", undefined, "unread:1"]) {
    store.fresh(KEY, fresh);
    await flush();
  }
  expect(ports.load).toHaveBeenCalledTimes(3);
});
