import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { WorkChat, type WorkChatProps } from "../ui/web";
import { current } from "../ui/web/view";
import { Dialog } from "../ui/web/WorkChatDialog";
import { hostPorts, parseKey } from "../ui/web/workChatPorts";
import type { GroupMessages } from "@contract";
import { ChatStore, author, keyOf, type Line } from "../ui/web/workChatState";

const contacts: WorkChatProps["contacts"] = {
  mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" },
  ada: { name: "Ada", role: "Engineer", online: true, subscription: "Claude" },
  leo: { name: "Leo", role: "Analyst", online: false, subscription: "Claude" },
};
const groups: NonNullable<WorkChatProps["groups"]> = {
  "dept-1": { name: "Engineering", members: ["mira", "ada"] },
};

function host(over: Partial<WorkChatProps> = {}): WorkChatProps {
  return {
    contacts,
    groups,
    onSelectThread: vi.fn(),
    paused: false,
    groupPaused: false,
    onTerminal: vi.fn(),
    onProfile: vi.fn(),
    onConnect: vi.fn(),
    loadConversation: vi.fn(async () => []),
    onSend: vi.fn(async () => ({ id: "l1", at: 1 })),
    loadGroup: vi.fn(async (): Promise<GroupMessages> => []),
    onSendGroup: vi.fn(async () => ({ id: "g1", at: 2 })),
    ...over,
  };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

const html = (p: WorkChatProps) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <WorkChat {...p} />
    </LocaleProvider>,
  );

test("a thread key keeps its kind: an id with ':' survives, and direct and group of one id are two keys", () => {
  expect(parseKey(keyOf({ kind: "group", id: "a:b" }))).toEqual({ kind: "group", id: "a:b" });
  expect(keyOf({ kind: "direct", id: "mira" })).not.toBe(keyOf({ kind: "group", id: "mira" }));
});

test("a direct thread uses the first delivery's API; a group thread uses loadGroup and onSendGroup with a clientId", async () => {
  const p = host();
  const ports = hostPorts(() => p);
  expect(await ports.send("direct:mira", "Hi", [], "c1")).toEqual({ id: "l1", at: 1 });
  expect(p.onSend).toHaveBeenCalledWith("mira", "Hi", []);
  await ports.load("group:dept-1");
  expect(p.loadGroup).toHaveBeenCalledWith("dept-1");
  expect(await ports.send("group:dept-1", "All", [], "c2")).toEqual({ id: "g1", at: 2 });
  expect(p.onSendGroup).toHaveBeenCalledWith("dept-1", "All", [], "c2");
  expect(p.loadConversation).not.toHaveBeenCalled();
});

test("drafts and letters taken late stay in their own key: nothing moves between a direct dialog and a group", async () => {
  let release!: (v: { id: string; at: number }) => void;
  const p = host({ onSendGroup: vi.fn(() => new Promise<{ id: string; at: number }>((r) => (release = r))) });
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:dept-1");
  store.open("direct:mira");
  await flush();
  store.draft("group:dept-1", "To the department");
  const sent = store.send("group:dept-1");
  store.draft("direct:mira", "Private draft");
  release({ id: "g1", at: 2 });
  await sent;
  expect(store.thread("group:dept-1").messages).toEqual([
    { who: "me", body: "To the department", id: "g1", at: 2 },
  ]);
  expect(store.thread("direct:mira").messages).toEqual([]);
  expect(store.thread("direct:mira").draft).toBe("Private draft");
});

test("every send gets its own clientId", async () => {
  const p = host();
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:dept-1");
  await flush();
  for (const text of ["one", "two"]) {
    store.draft("group:dept-1", text);
    await store.send("group:dept-1");
  }
  const ids = vi.mocked(p.onSendGroup!).mock.calls.map((c) => c[3]);
  expect(ids).toHaveLength(2);
  expect(ids[0]).not.toBe(ids[1]);
});

test("in a group only a member the server listed is named as the sender", () => {
  const whose = { members: ["mira", "ada"] };
  const lines: Line[] = [
    { who: "agent", agentId: "ada", body: "member" },
    { who: "agent", agentId: "leo", body: "not a member" },
    { who: "person", personId: "kira", name: "Kira", body: "from Telegram", via: "telegram" },
    { who: "me", body: "mine" },
  ];
  expect(lines.map((l) => author(l, whose, contacts))).toEqual([
    { kind: "name", name: "Ada" },
    { kind: "outsider" },
    { kind: "name", name: "Kira" },
    { kind: "me" },
  ]);
  expect(author({ who: "mira", body: "x" }, { direct: "mira" }, contacts)).toEqual({ kind: "name", name: "Mira" });
});

test("an agent who has left the crew keeps its name in the group", () => {
  const gone = { ...contacts, leo: { ...contacts.ada!, name: "Leo", left: true } };
  expect(author({ who: "agent", agentId: "leo", body: "before leaving" }, { members: ["mira"] }, gone)).toEqual({
    kind: "name",
    name: "Leo",
  });
});

test("the group feed shows an agent outside the group without its name", async () => {
  const p = host({
    loadGroup: async () => [
      { who: "agent", agentId: "ada", body: "From Ada" },
      { who: "agent", agentId: "leo", body: "From Leo" },
    ],
  });
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:dept-1");
  await flush();
  const out = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Dialog {...p} open={{ kind: "group", id: "dept-1" }} store={store} onBack={vi.fn()} />
    </LocaleProvider>,
  );
  expect(out).toMatch(/Ada<\/small><div[^>]*><p>From Ada/);
  expect(out).toMatch(/Not in this group<\/small><div[^>]*><p>From Leo/);
  expect(out).not.toMatch(/Leo<\/small><div[^>]*><p>From Leo/);
});

test("the group feed signs the lines of an agent who left by its name, and the list does not offer it", async () => {
  const { leo, ...crew } = contacts;
  const p = host({
    contacts: crew,
    profiles: { ...crew, leo: { ...leo!, left: true } },
    selected: { kind: "group", id: "dept-1" },
    loadGroup: async () => [{ who: "agent", agentId: "leo", body: "From Leo" }],
  });
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:dept-1");
  await flush();
  const out = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Dialog {...p} open={{ kind: "group", id: "dept-1" }} store={store} onBack={vi.fn()} />
    </LocaleProvider>,
  );
  expect(out).toMatch(/Leo<\/small><div[^>]*><p>From Leo/);
  expect(html(p)).not.toContain("Leo");
});

test("a selected group shows its members and no terminal", () => {
  const out = html(host({ onCreateGroup: vi.fn(), selected: { kind: "group", id: "dept-1" } }));
  expect(out).toContain("Groups");
  expect(out).toContain("New group");
  expect(out).toContain("Engineering");
  expect(out).toContain("2 agents: Mira, Ada");
  expect(out).not.toContain('aria-label="Meeting with the department"');
  expect(out).not.toContain('aria-label="Terminal"');
});

test("selected wins over selectedId; a thread that is gone is not open", () => {
  expect(current({ contacts, groups, selectedId: "mira", selected: { kind: "group", id: "dept-1" } })).toEqual({
    kind: "group",
    id: "dept-1",
  });
  expect(current({ contacts, groups, selected: { kind: "group", id: "gone" } })).toBeUndefined();
  expect(current({ contacts, selectedId: "ada" })).toEqual({ kind: "direct", id: "ada" });
});

test("a group line from Telegram or Slack says where it came from, a line without via says nothing", async () => {
  const p = host({
    loadGroup: async () => [
      { who: "person", personId: "kira", name: "Kira", body: "From Telegram", via: "telegram" },
      { who: "person", personId: "lev", name: "Lev", body: "From Slack", via: "slack" },
      { who: "agent", agentId: "ada", body: "From Ada" },
    ],
  });
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:dept-1");
  await flush();
  const shown = (language: "en" | "ru") =>
    renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Dialog {...p} open={{ kind: "group", id: "dept-1" }} store={store} onBack={vi.fn()} />
      </LocaleProvider>,
    );
  const en = shown("en");
  expect(en).toMatch(/via Telegram<\/small><div[^>]*><p>From Telegram/);
  expect(en).toMatch(/via Slack<\/small><div[^>]*><p>From Slack/);
  expect(en).not.toMatch(/via (Telegram|Slack)<\/small><div[^>]*><p>From Ada/);
  expect(shown("ru")).toMatch(/из Slack<\/small><div[^>]*><p>From Slack/);
});

test("groupPaused closes only the groups: a member who is not the owner writes in the group while direct dialogs stay closed", async () => {
  const typed = async (p: WorkChatProps, key: string) => {
    const store = new ChatStore(hostPorts(() => p));
    store.open(key);
    await flush();
    store.draft(key, "Hello");
    const open = parseKey(key);
    const out = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Dialog {...p} open={open} store={store} onBack={vi.fn()} />
      </LocaleProvider>,
    );
    return { canSend: store.canSend(key), disabled: /<textarea[^>]*disabled/.test(out) };
  };
  const split = host({ paused: true, groupPaused: false });
  expect(await typed(split, "group:dept-1")).toEqual({ canSend: true, disabled: false });
  expect(await typed(split, "direct:mira")).toEqual({ canSend: false, disabled: true });
  // groupPaused alone closes the groups and leaves direct dialogs open.
  const groupsOnly = host({ paused: false, groupPaused: true });
  expect(await typed(groupsOnly, "group:dept-1")).toEqual({ canSend: false, disabled: true });
  expect(await typed(groupsOnly, "direct:mira")).toEqual({ canSend: true, disabled: false });
});

test("a participant can ask an agent in the lounge without opening a direct chat", async () => {
  const p = host({ paused: true, groupPaused: false, groups: { crew: { name: "Lounge", members: ["mira", "ada"] } } });
  const store = new ChatStore(hostPorts(() => p));
  store.open("group:crew");
  await flush();
  store.draft("group:crew", "@Ada How did the tests go?");
  expect(await store.send("group:crew")).toBe(true);
  expect(p.onSendGroup).toHaveBeenCalledWith("crew", "@Ada How did the tests go?", [], expect.any(String));
  expect(p.onSend).not.toHaveBeenCalled();
});

test("an open group is read in place when the summary names a line it has not got, and once more after a send under way", async () => {
  let lines: GroupMessages = [{ who: "me", body: "one", id: "l1", at: 1 }];
  const load = vi.fn(async () => lines);
  let taken!: (v: { id: string; at: number }) => void;
  const store = new ChatStore({ load, send: () => new Promise((r) => (taken = r)), paused: () => false });
  store.open("group:dept-1");
  await flush();
  const said = (id: string) => ({ who: "agent" as const, agentId: "ada", body: id, id, at: 2 });
  lines = [...lines, said("l2")];
  store.fresh("group:dept-1", "l2");
  // In place: the lines stay on the screen while they are read.
  expect(store.thread("group:dept-1").loading).toBe(false);
  await flush();
  expect(store.thread("group:dept-1").messages?.map((m) => m.id)).toEqual(["l1", "l2"]);
  store.fresh("group:dept-1", "l2");
  expect(load).toHaveBeenCalledTimes(2);
  store.draft("group:dept-1", "All");
  const sending = store.send("group:dept-1");
  lines = [...lines, { who: "me", body: "All", id: "g1", at: 3 }, said("l3")];
  store.fresh("group:dept-1", "l3");
  expect(load).toHaveBeenCalledTimes(2);
  taken({ id: "g1", at: 3 });
  await sending;
  await flush();
  expect(store.thread("group:dept-1").messages?.map((m) => m.id)).toEqual(["l1", "l2", "g1", "l3"]);
});

const said = (id: string) => ({ who: "agent" as const, agentId: "ada", body: id, id, at: 2 });

test("a read of a group that failed is asked again after a second, while its line is missing and it is open", async () => {
  let fails = false;
  let lines: GroupMessages = [said("l1")];
  const load = vi.fn(async () => {
    if (fails) throw new Error("lost");
    return lines;
  });
  const store = new ChatStore({ load, send: async () => ({ id: "g1", at: 3 }), paused: () => false });
  store.open("group:dept-1");
  await flush();
  vi.useFakeTimers();
  try {
    fails = true;
    lines = [said("l1"), said("l2")];
    store.fresh("group:dept-1", "l2");
    await vi.advanceTimersByTimeAsync(999);
    expect(load).toHaveBeenCalledTimes(2);
    fails = false;
    await vi.advanceTimersByTimeAsync(1);
    expect(store.thread("group:dept-1").messages?.map((m) => m.id)).toEqual(["l1", "l2"]);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(load).toHaveBeenCalledTimes(3);
    // Left: nothing is asked for it any more.
    fails = true;
    store.fresh("group:dept-1", "l3");
    await vi.advanceTimersByTimeAsync(0);
    store.open(undefined);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(load).toHaveBeenCalledTimes(4);
  } finally {
    vi.useRealTimers();
  }
});

test("a send that began while a group was being read: the line is read after the send", async () => {
  let lines: GroupMessages = [said("l1")];
  let read!: () => void;
  let held = false;
  const load = vi.fn(async () => {
    const now = lines;
    if (held) await new Promise<void>((r) => (read = r));
    return now;
  });
  let taken!: (v: { id: string; at: number }) => void;
  const store = new ChatStore({ load, send: () => new Promise((r) => (taken = r)), paused: () => false });
  store.open("group:dept-1");
  await flush();
  held = true;
  lines = [said("l1"), said("l2")];
  store.fresh("group:dept-1", "l2");
  store.draft("group:dept-1", "All");
  const sending = store.send("group:dept-1");
  read();
  await flush();
  held = false;
  taken({ id: "g1", at: 3 });
  await sending;
  await flush();
  expect(store.thread("group:dept-1").messages?.map((m) => m.id)).toContain("l2");
});
