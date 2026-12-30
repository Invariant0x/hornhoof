import { expect, test, vi } from "vitest";
import { ReadMarks } from "../ui/web/readMarks";
import { ChatStore, matching, toggled, type ChatPorts, type Line, type Messages } from "../ui/web/workChatState";

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const mira = (body: string): Line[] => [{ who: "mira", body }];

function rig(over: Partial<ChatPorts> = {}) {
  let paused = false;
  const ports: ChatPorts = {
    load: vi.fn(async (): Promise<Messages> => []),
    send: vi.fn(async () => mira("ok")),
    paused: () => paused,
    ...over,
  };
  const store = new ChatStore(ports);
  return { store, ports, pause: (v: boolean) => (paused = v) };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

test("a thread is loaded once when it is opened, and reopening does not load it again", async () => {
  const { store, ports } = rig({ load: vi.fn(async () => [{ who: "mira" as const, body: "Hi" }]) });
  store.open("a");
  await flush();
  store.open("a");
  await flush();
  expect(ports.load).toHaveBeenCalledTimes(1);
  expect(store.thread("a").messages).toEqual([{ who: "mira", body: "Hi" }]);
});

test("your line has the time of sending at once and keeps it when the server's line takes its place", async () => {
  const saved = deferred<Line[]>();
  const { store } = rig({ send: () => saved.promise });
  store.open("group:crew");
  await flush();
  vi.useFakeTimers({ now: 1_000 });
  store.draft("group:crew", "mine");
  const sent = store.send("group:crew");
  expect(store.thread("group:crew").messages).toEqual([{ who: "me", body: "mine", at: 1_000 }]);
  saved.resolve([{ who: "me", body: "mine", id: "g-1", at: 61_000 }]);
  await sent;
  vi.useRealTimers();
  expect(store.thread("group:crew").messages).toEqual([{ who: "me", body: "mine", id: "g-1", at: 1_000 }]);
});

test("onSend gets the feed before the new message, and the answer is appended", async () => {
  const history: Messages = [
    { who: "me", body: "One" },
    { who: "mira", body: "Two" },
  ];
  const { store, ports } = rig({ load: async () => history });
  store.open("a");
  await flush();
  store.draft("a", "  Three  ");
  expect(await store.send("a")).toBe(true);
  expect(ports.send).toHaveBeenCalledWith("a", "Three", history, expect.any(String), expect.any(Function));
  expect(store.thread("a").messages).toEqual([...history, { who: "me", body: "Three", at: expect.any(Number) }, { who: "mira", body: "ok" }]);
  expect(store.thread("a").draft).toBe("");
});

test("only one send is in flight: a second press while sending does not call onSend again", async () => {
  const answer = deferred<string>();
  const { store, ports } = rig({ send: vi.fn(() => answer.promise.then(mira)) });
  store.open("a");
  await flush();
  store.draft("a", "Hello");
  const first = store.send("a");
  store.draft("a", "Hello again");
  expect(await store.send("a")).toBe(false);
  answer.resolve("Hi");
  await first;
  expect(ports.send).toHaveBeenCalledTimes(1);
  expect(store.thread("a").draft).toBe("Hello again");
});

test("a network error keeps the text: it returns to the draft and nothing is lost", async () => {
  const answer = deferred<string>();
  const { store } = rig({ send: () => answer.promise.then(mira) });
  store.open("a");
  await flush();
  store.draft("a", "Important");
  const sent = store.send("a");
  store.draft("a", "typed meanwhile");
  answer.reject(new Error("network"));
  expect(await sent).toBe(false);
  expect(store.thread("a").messages).toEqual([]);
  expect(store.thread("a").draft).toBe("Important\ntyped meanwhile");
  expect(store.thread("a").error).toBe("send");
});

test("switching agents keeps each draft and each answer; a late answer lands in its own thread", async () => {
  const answer = deferred<string>();
  const { store } = rig({ send: (id) => (id === "a" ? answer.promise.then(mira) : Promise.resolve(mira("from b"))) });
  store.open("a");
  store.open("b");
  await flush();
  store.draft("a", "Question to a");
  const sent = store.send("a");
  store.draft("b", "draft for b");
  answer.resolve("answer of a");
  await sent;
  expect(store.thread("a").messages).toEqual([
    { who: "me", body: "Question to a", at: expect.any(Number) },
    { who: "mira", body: "answer of a" },
  ]);
  expect(store.thread("b").messages).toEqual([]);
  expect(store.thread("b").draft).toBe("draft for b");
});

test("an older load never overwrites a newer one", async () => {
  const first = deferred<Messages>();
  const second = deferred<Messages>();
  const loads = [first, second];
  const { store } = rig({ load: () => loads.shift()!.promise });
  const a = store.load("a");
  const b = store.load("a");
  second.resolve([{ who: "mira", body: "new" }]);
  await b;
  first.resolve([{ who: "mira", body: "old" }]);
  await a;
  expect(store.thread("a").messages).toEqual([{ who: "mira", body: "new" }]);
});

test("a failed load can be retried and does not invent messages", async () => {
  let fail = true;
  const { store } = rig({
    load: async () => {
      if (fail) throw new Error("down");
      return [{ who: "mira", body: "real" }];
    },
  });
  store.open("a");
  await flush();
  expect(store.thread("a")).toMatchObject({ error: "load", loading: false });
  expect(store.thread("a").messages).toBeUndefined();
  expect(store.canSend("a")).toBe(false);
  fail = false;
  await store.load("a");
  expect(store.thread("a").messages).toEqual([{ who: "mira", body: "real" }]);
});

test("nothing is sent while paused, before the conversation loaded, or with an empty draft", async () => {
  const gate = deferred<Messages>();
  const { store, ports, pause } = rig({ load: () => gate.promise });
  store.open("a");
  store.draft("a", "Early");
  expect(await store.send("a")).toBe(false);
  gate.resolve([]);
  await flush();
  pause(true);
  expect(await store.send("a")).toBe(false);
  pause(false);
  store.draft("a", "   ");
  expect(await store.send("a")).toBe(false);
  expect(ports.send).not.toHaveBeenCalled();
});

test("search matches name, role and task; ticks keep the host's order", () => {
  const contacts = {
    mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" },
    ada: { name: "Ada", role: "Engineer", online: false, subscription: "Claude", task: "Release notes" },
  };
  expect(matching(contacts, "")).toEqual(["mira", "ada"]);
  expect(matching(contacts, " ENGIN ")).toEqual(["ada"]);
  expect(matching(contacts, "release")).toEqual(["ada"]);
  expect(matching(contacts, "zzz")).toEqual([]);
  expect(toggled(toggled([], "ada", contacts), "mira", contacts)).toEqual(["mira", "ada"]);
  expect(toggled(["mira", "ada"], "mira", contacts)).toEqual(["ada"]);
  expect(toggled(["gone", "ada"], "mira", contacts)).toEqual(["mira", "ada"]);
});

test("a double Enter sends once: two sends in the same tick call onSend once", async () => {
  const { store, ports } = rig();
  store.open("a");
  await flush();
  store.draft("a", "Once");
  const both = await Promise.all([store.send("a"), store.send("a")]);
  expect(both).toEqual([true, false]);
  expect(ports.send).toHaveBeenCalledTimes(1);
  expect(store.thread("a").messages).toEqual([
    { who: "me", body: "Once", at: expect.any(Number) },
    { who: "mira", body: "ok" },
  ]);
});

test("a network error keeps the text in the composer of that agent only", async () => {
  const { store } = rig({ send: async () => Promise.reject(new Error("offline")) });
  store.open("a");
  store.open("b");
  await flush();
  store.draft("a", "Keep me");
  await store.send("a");
  expect(store.thread("a").draft).toBe("Keep me");
  expect(store.thread("b").draft).toBe("");
});

test("switching contacts (also while the host shows a meeting) never sends again; a thread opened again is loaded once anew", async () => {
  const { store, ports } = rig();
  store.open("a");
  await flush();
  store.draft("a", "Asked once");
  await store.send("a");
  for (const id of ["b", "a", "b", "a"]) store.open(id);
  await flush();
  expect(ports.send).toHaveBeenCalledTimes(1);
  // a, b, then a again (READ: no stale tail); b and a are still loading on the next switches, so nothing more.
  expect(ports.load).toHaveBeenCalledTimes(3);
});

const crew = "group:crew";
/** Letter ids are random: these stand in no order of their own. */
const ID = ["f3b1c2d4-0000-4000-8000-000000000001", "9c07aa10-0000-4000-8000-000000000002", "d44e0b7a-0000-4000-8000-000000000003",
  "0a9f5e31-0000-4000-8000-000000000004", "b2c8d906-0000-4000-8000-000000000005", "1e6a7f52-0000-4000-8000-000000000006"];
const me = (body: string, id?: string): Line => ({ who: "me", body, ...(id ? { id } : {}) });
const agent = (agentId: string, id: string): Line => ({ who: "agent", agentId, body: `from ${agentId}`, id });
const bodies = (store: ChatStore) => store.thread(crew).messages?.map((m) => m.body);

/** A group as the host's ports give it: `log` is the server's, the POST gives the saved line back. */
async function group(over: Partial<ChatPorts> = {}) {
  const log: Line[] = [me("before", ID[0])];
  const load = vi.fn(async () => [...log]);
  const send = vi.fn(async (_: string, body: string) => {
    const saved = me(body, ID[log.length]);
    log.push(saved);
    return [saved];
  });
  const r = rig({ load, send, ...over });
  r.store.open(crew);
  await flush();
  return { ...r, log, load };
}

test("after sending the field is free at once, and each answer is seen as it comes, though one agent is silent", async () => {
  const { store, log } = await group();
  store.draft(crew, "all, status?");
  await store.send(crew);
  expect(store.thread(crew).sending).toBe(false);
  store.draft(crew, "and more");
  expect(store.canSend(crew)).toBe(true);
  log.push(agent("ada", ID[2]!));
  await store.poll(crew);
  expect(bodies(store)).toEqual(["before", "all, status?", "from ada"]);
  log.push(agent("bo", ID[3]!));
  await store.poll(crew);
  expect(bodies(store)).toEqual(["before", "all, status?", "from ada", "from bo"]);
});

test("a line of another person appears in the open group", async () => {
  const { store, log } = await group();
  log.push({ who: "person", personId: "eve", name: "Eve", body: "hello", id: ID[1] });
  await store.poll(crew);
  expect(bodies(store)).toEqual(["before", "hello"]);
});

test("a line is never shown twice, and lines stand in the server's order", async () => {
  const late = deferred<Line[]>();
  const { store, log } = await group();
  const twice = [agent("ada", ID[1]!), agent("ada", ID[1]!)];
  log.push(twice[0]!);
  await Promise.all([store.poll(crew), store.poll(crew)]);
  expect(bodies(store)).toEqual(["before", "from ada"]);
  // A reading that was under way when a letter went out is left for the next turn.
  const slow = await group({ send: () => late.promise });
  slow.store.draft(crew, "mine");
  const reading = slow.store.poll(crew);
  slow.log.push(agent("bo", ID[1]!), me("mine", ID[2]!));
  const sending = slow.store.send(crew);
  await reading;
  await slow.store.poll(crew);
  expect(bodies(slow.store)).toEqual(["before", "mine"]);
  late.resolve([me("mine", ID[2]!)]);
  await sending;
  await slow.store.poll(crew);
  expect(slow.store.thread(crew).messages).toEqual([me("before", ID[0]!), agent("bo", ID[1]!), { ...me("mine", ID[2]!), at: expect.any(Number) }]);
});

test("a refused letter comes back into the field, and a failed reading changes nothing", async () => {
  const no = deferred<Line[]>();
  const { store, ports } = await group({ send: () => no.promise });
  store.draft(crew, "first");
  const sending = store.send(crew);
  store.draft(crew, "typed meanwhile");
  no.reject(new Error("refused"));
  expect(await sending).toBe(false);
  expect(store.thread(crew).draft).toBe("first\ntyped meanwhile");
  expect(bodies(store)).toEqual(["before"]);
  vi.mocked(ports.load).mockRejectedValueOnce(new Error("offline"));
  await store.poll(crew);
  expect(bodies(store)).toEqual(["before"]);
});

test("a line saved between the last reading and your letter comes with the next reading, in the server's order", async () => {
  const { store, log } = await group();
  log.push(agent("ada", ID[1]!));
  store.draft(crew, "mine");
  await store.send(crew);
  await store.poll(crew);
  expect(bodies(store)).toEqual(["before", "from ada", "mine"]);
  await store.poll(crew);
});

const dm = "direct:mira";

/** A direct dialog as the host gives it: a letter is taken into the box first, the answer comes later.
    `log` is what the host's reading gives. */
async function direct(over: Partial<ChatPorts> = {}) {
  const log: Line[] = [];
  const letters: Array<{ take: () => void; answer: (text: string) => void; fail: (e: unknown) => void }> = [];
  const send = vi.fn((_: string, body: string, __: Line[], ___: string, told?: (r: "delivered") => void) => {
    const reply = deferred<Line[]>();
    letters.push({
      take: () => {
        log.push({ who: "me", body });
        told?.("delivered");
      },
      answer: (text) => reply.resolve(mira(text)),
      fail: reply.reject,
    });
    return reply.promise;
  });
  const load = vi.fn(async () => [...log]);
  const r = rig({ send, load, ...over });
  r.store.open(dm);
  await flush();
  const write = (text: string) => {
    r.store.draft(dm, text);
    return r.store.send(dm);
  };
  const shown = () => r.store.thread(dm).messages?.map((m) => m.body);
  return { ...r, log, letters, load, send, write, shown };
}

test("a letter taken into the box frees the field, and the next one can go before the answer", async () => {
  const d = await direct();
  const first = d.write("one");
  d.store.draft(dm, "two");
  expect(d.store.canSend(dm)).toBe(false);
  d.letters[0]!.take();
  expect(await first).toBe(true);
  expect(d.store.canSend(dm)).toBe(true);
  void d.store.send(dm);
  expect(d.shown()).toEqual(["one", "two"]);
  expect(d.store.thread(dm).messages?.[0]).toMatchObject({ receipt: "delivered" });
});

test("a letter that is in the box shows the clock, never the mark of delivery, and the field is free", async () => {
  const d = await direct({
    send: (_, __, ___, ____, told) => {
      told?.("deferred");
      return Promise.reject(Object.assign(new Error("paused"), { saved: true }));
    },
  });
  expect(await d.write("one")).toBe(true);
  expect(d.store.thread(dm)).toMatchObject({ sending: false, draft: "" });
  expect(d.store.thread(dm).messages).toEqual([{ who: "me", body: "one", receipt: "deferred", at: expect.any(Number) }]);
});

test("two waiting letters answered by one request show that answer once, after both", async () => {
  const d = await direct();
  void d.write("one");
  d.letters[0]!.take();
  await flush();
  void d.write("two");
  d.letters[1]!.take();
  await flush();
  d.log.push({ who: "mira", body: "both done" });
  d.letters[0]!.answer("both done");
  d.letters[1]!.answer("both done");
  await flush();
  expect(d.shown()).toEqual(["one", "two", "both done"]);
});

test("a reading made while the answer is awaited does not bring it in twice", async () => {
  const d = await direct();
  void d.write("one");
  d.letters[0]!.take();
  await flush();
  d.log.push({ who: "mira", body: "done" });
  d.store.open(dm, "newer");
  await flush();
  expect(d.shown()).toEqual(["one", "done"]);
  d.letters[0]!.answer("done");
  await flush();
  expect(d.shown()).toEqual(["one", "done"]);
});

test("an answer that comes while the next letter is on its way stays, and keeps that letter's send off", async () => {
  const d = await direct();
  void d.write("one");
  d.letters[0]!.take();
  await flush();
  void d.write("two");
  d.letters[0]!.answer("first done");
  await flush();
  expect(d.shown()).toEqual(["one", "two", "first done"]);
  expect(d.store.thread(dm).sending).toBe(true);
});

test("a refused letter comes back before what was typed; a taken one is never given back", async () => {
  const d = await direct();
  const refused = d.write("one");
  d.store.draft(dm, "typed meanwhile");
  d.letters[0]!.fail(new Error("refused"));
  expect(await refused).toBe(false);
  expect(d.store.thread(dm).draft).toBe("one\ntyped meanwhile");
  const taken = d.write("two");
  d.letters[1]!.take();
  expect(await taken).toBe(true);
  d.letters[1]!.fail(new Error("the answer was lost"));
  await flush();
  expect(d.store.thread(dm).draft).toBe("");
  expect(d.shown()).toEqual(["two"]);
});

test("a line sent again after a lost answer carries the same client id, until the thread takes a letter", async () => {
  const ids: string[] = [];
  let lost = true;
  const store = new ChatStore({
    load: async () => [],
    send: async (_key, _text, _history, clientId) => {
      ids.push(clientId);
      if (lost) throw new Error("the answer was lost");
      return [];
    },
    paused: () => false,
  });
  const key = "group:crew";
  store.open(key);
  await new Promise((r) => setTimeout(r, 0));
  const send = async (text: string) => {
    store.draft(key, text);
    await store.send(key);
    return ids.at(-1);
  };
  const first = await send("ok");
  expect(await send("ok")).toBe(first);
  expect(await send("other")).not.toBe(first);
  const again = await send("ok");
  lost = false;
  expect(await send("ok")).toBe(again);
  // Taken: the same words later are a new line.
  expect(await send("ok")).not.toBe(again);
});

test("a client id the server says was used for another letter is not offered again", async () => {
  const ids: string[] = [];
  const store = new ChatStore({
    load: async () => [],
    send: async (_key, _text, _history, clientId) => {
      ids.push(clientId);
      throw Object.assign(new Error("reused"), { code: "used_id" });
    },
    paused: () => false,
  });
  store.open("group:crew");
  await new Promise((r) => setTimeout(r, 0));
  store.draft("group:crew", "ok");
  await store.send("group:crew");
  await store.send("group:crew");
  expect(ids[1]).not.toBe(ids[0]);
});

test("a refused recording kept as a chip goes again as the same letter", async () => {
  const ids: string[] = [];
  const store = new ChatStore({
    load: async () => [],
    send: async (_key, _text, _history, clientId) => {
      ids.push(clientId);
      throw new Error("the answer was lost");
    },
    paused: () => false,
    media: () => ({
      upload: async () => ({ id: "a".repeat(32), name: "v.webm", type: "audio/webm", size: 1 }),
      remove: async () => undefined,
      url: () => "",
    }),
  });
  const key = "group:crew";
  store.open(key);
  await new Promise((r) => setTimeout(r, 0));
  const file = new File(["x"], "v.webm");
  await expect(store.sendVoice(key, file)).rejects.toThrow();
  store.keepRecording(key, file);
  await store.send(key);
  expect(ids).toHaveLength(2);
  expect(ids[1]).toBe(ids[0]);
});

test("a history that did not load is read again when the revision changes, as it does when the server is back", async () => {
  const load = vi
    .fn<ChatPorts["load"]>(async () => [{ who: "mira", body: "back" }])
    .mockRejectedValueOnce(new Error("no server"));
  const store = new ChatStore({ load, send: async () => [], paused: () => false });
  const key = "direct:mira";
  store.open(key, "1The connection to the server is lost");
  await flush();
  expect(store.thread(key).error).toBe("load");
  store.open(key, "1");
  await flush();
  expect(store.thread(key)).toMatchObject({ error: undefined, messages: [{ who: "mira", body: "back" }] });
});

test("the unread mark and the days follow the server's order, whatever the ids are", async () => {
  const day = 24 * 60 * 60 * 1000;
  const line = (n: number, at: number): Line => ({ ...agent("ada", ID[n]!), at });
  const read = [line(0, day), line(1, 2 * day)];
  const marked: number[] = [];
  const marks = new ReadMarks((_, at) => marked.push(at));
  const { store } = rig({ load: async () => [...read] });
  store.open(crew);
  await flush();
  marks.shown(crew, store.thread(crew).messages!);
  read.push(line(3, 3 * day));
  await store.poll(crew);
  marks.shown(crew, store.thread(crew).messages!);
  expect(marked).toEqual([2 * day, 3 * day]);
  expect(store.thread(crew).messages!.map((m) => m.at)).toEqual([day, 2 * day, 3 * day]);
});

test("a line that left the latest reading stays above it", async () => {
  const read = [agent("ada", ID[0]!), agent("bo", ID[1]!)];
  const { store } = rig({ load: async () => [...read] });
  store.open(crew);
  await flush();
  read.shift();
  read.push(agent("cy", ID[3]!));
  await store.poll(crew);
  expect(bodies(store)).toEqual(["from ada", "from bo", "from cy"]);
});
