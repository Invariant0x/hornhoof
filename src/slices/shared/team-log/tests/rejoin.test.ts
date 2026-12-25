// F08 · entering a meeting again. The host calls onMeeting(task) every time, each call with a new gathering id.
// The task's owners seed an EMPTY meeting; after that the members belong to the captain (invite / exclude).
import { expect, test, vi } from "vitest";
import { scopeOf, meetingSession, participants, type Runtime } from "../ui/web/meeting";
import { boot, department, journal } from "./department";
import { deferred } from "./deferred";

type Deliver = NonNullable<Runtime["deliver"]>;
const ok: Deliver = async () => "ok";
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const ids = (members: readonly { id: string }[] | undefined) => (members ?? []).map((m) => m.id).sort();

test("R1: a second entry from the task keeps the captain's guest and the answer under way", async () => {
  const d = department(3);
  const [a, b, c] = d.ids as [string, string, string];
  const slow = deferred<string>();
  const deliver = vi.fn<Deliver>((m) => (m.recipientId === c ? slow.promise : Promise.resolve("ok")));
  const { engine, ref, j } = boot(d, deliver);
  await engine.load();
  expect(await engine.initialize([a, b], undefined, "gather-1")).toBe(true);
  expect(await engine.action({ id: "i1", type: "invite", agentIds: [c] })).toBe(true);
  expect(await engine.send({ type: "send", mode: "chat", text: "Status?", to: [c] })).toBe(true);
  await vi.waitFor(() => expect(deliver).toHaveBeenCalledTimes(1));
  const writes = j.writes();
  const lines = ref.s!.meeting.lines.length;

  expect(await engine.initialize([a, b], undefined, "gather-2")).toBe(true);
  expect(ids(ref.s?.meeting.members), "the guest of the captain was removed by the second entry").toEqual([a, b, c]);
  expect(j.writes(), "the second entry wrote to the journal").toBe(writes);
  expect(ref.s?.meeting.lines, "the second entry added a line").toHaveLength(lines);
  expect(deliver).toHaveBeenCalledTimes(1);
  expect(deliver.mock.calls[0]![0].signal?.aborted, "the answer under way was cut").toBe(false);
  expect(ref.s?.active.size).toBe(1);
  slow.resolve("done");
  await vi.waitFor(() => expect(ref.s?.meeting.lines.some((l) => l.author.id === c && l.status === "answered")).toBe(true));
  engine.dispose();
});

test("R1: an owner the captain removed does not come back with the next entry", async () => {
  const d = department(2);
  const [a, b] = d.ids as [string, string];
  const { engine, ref, j } = boot(d, ok);
  await engine.load();
  expect(await engine.initialize([a, b], undefined, "gather-1")).toBe(true);
  expect(await engine.action({ id: "x1", type: "exclude", agentIds: [b] })).toBe(true);
  const writes = j.writes();
  expect(await engine.initialize([a, b], undefined, "gather-2")).toBe(true);
  expect(ids(ref.s?.meeting.members), "the removed owner was brought back").toEqual([a]);
  expect(j.writes()).toBe(writes);
  engine.dispose();
});

test("R1: an entry with a message only adds guests and asks only the ones named", async () => {
  const d = department(4);
  const [a, b, c, e] = d.ids as [string, string, string, string];
  const deliver = vi.fn<Deliver>(ok);
  const { engine, ref } = boot(d, deliver);
  await engine.load();
  expect(await engine.initialize([a, b, c], undefined, "gather-1")).toBe(true);
  expect(await engine.initialize([a, b], "Status?", "message-2")).toBe(true);
  expect(ids(ref.s?.meeting.members), "a member was removed by an entry with a message").toEqual([a, b, c]);
  await vi.waitFor(() => expect(deliver).toHaveBeenCalledTimes(2));
  expect(deliver.mock.calls.map((call) => call[0].recipientId).sort()).toEqual([a, b]);
  expect(await engine.initialize([a, e], "Again?", "message-3")).toBe(true);
  expect(ids(ref.s?.meeting.members), "a new guest was not added, or a member was removed").toEqual([a, b, c, e]);
  engine.dispose();
});

test("R1: the first entry seeds an empty meeting once, also after a reload", async () => {
  const d = department(2);
  const [a, b] = d.ids as [string, string];
  const first = boot(d, ok);
  await first.engine.load();
  expect(await first.engine.initialize([a, b], undefined, "gather-1")).toBe(true);
  expect(ids(first.ref.s?.meeting.members)).toEqual([a, b]);
  expect(first.j.writes()).toBe(1);
  expect(await first.engine.initialize([a, b], undefined, "gather-1")).toBe(true);
  first.engine.dispose();
  const again = boot(d, ok, first.j);
  await again.engine.load();
  expect(await again.engine.initialize([a, b], undefined, "gather-1")).toBe(true);
  expect(first.j.writes()).toBe(1);
  again.engine.dispose();
});

test("R5: entering twice and coming back writes one message and calls the model once per guest", async () => {
  const d = department(2);
  const [a, b] = d.ids as [string, string];
  const deliver = vi.fn<Deliver>(ok);
  const store = journal();
  const task = boot(d, deliver, store);
  await task.engine.load();
  expect(await task.engine.initialize([a, b], "Hi", "message-1")).toBe(true);
  await vi.waitFor(() => expect(task.ref.s?.meeting.lines.filter((l) => l.status === "answered")).toHaveLength(2));
  for (const [text, key] of [["Hi", "message-1"], [undefined, "gather-2"], [undefined, "gather-3"]] as const)
    expect(await task.engine.initialize([a, b], text, key)).toBe(true);
  expect(task.ref.s?.meeting.lines, "a line was added by an entry").toHaveLength(3);
  expect(deliver).toHaveBeenCalledTimes(2);
  task.engine.dispose();

  const project = boot(d, deliver, store, "project");
  await project.engine.load();
  expect(project.ref.s?.meeting.lines, "the task's history leaked into the project").toHaveLength(0);
  expect(await project.engine.initialize([a], "Plan?", "message-4")).toBe(true);
  await vi.waitFor(() => expect(project.ref.s?.meeting.lines).toHaveLength(2));
  expect(store.room("task/dept")?.lines, "the project's message leaked into the task").toHaveLength(3);
  expect(store.room("project")?.lines).toHaveLength(2);
  project.engine.dispose();

  const back = boot(d, deliver, store);
  await back.engine.load();
  expect(await back.engine.initialize([a, b], undefined, "gather-5")).toBe(true);
  expect(back.ref.s?.meeting.lines).toHaveLength(3);
  expect(deliver).toHaveBeenCalledTimes(3);
  back.engine.dispose();
});

test("R7: a saved task opens its own meeting for the connected owners only", async () => {
  const d = department(2);
  const [a, b] = d.ids as [string, string];
  d.directory.subscriptions.find((s) => s.id === "p1")!.enabled = false;
  d.runtime.roster = participants(d.runtime);
  const connected = (_: unknown, m: { id: string }) => d.runtime.roster.some((p) => p.id === m.id && p.route);
  const task = { id: "saved-7", title: "Saved task", ownerIds: [a, b], status: "active" as const, detail: "" };
  const session = meetingSession(d.directory, task.ownerIds, { task }, connected, () => "gather-7");
  expect(session.initialIds).toEqual([a]);
  const scope = scopeOf(session.task);
  expect(scope).toBe("task/saved-7");

  const { engine, ref, j } = boot(d, ok, journal(), scope);
  await engine.load();
  expect(await engine.initialize(session.initialIds ?? [], session.initialMessage, session.initialMessageId)).toBe(true);
  expect(ids(ref.s?.meeting.members), "an owner who is not connected was invited").toEqual([a]);
  const writes = j.writes();
  expect(await engine.initialize(session.initialIds ?? [], undefined, "gather-8")).toBe(true);
  expect(j.writes(), "opening the saved task again wrote to the meeting").toBe(writes);
  engine.dispose();
});

test("R2: a late answer of a member excluded after a pause is not written", async () => {
  const d = department(2);
  const [a, b] = d.ids as [string, string];
  const late = { a: deferred<string>(), b: deferred<string>() };
  const deliver = vi.fn<Deliver>((m) => (m.recipientId === a ? late.a.promise : late.b.promise));
  const { engine, ref, j } = boot(d, deliver);
  await engine.load();
  expect(await engine.participants([a, b])).toBe(true);
  expect(await engine.send({ type: "send", mode: "chat", text: "Status?", to: [a, b] })).toBe(true);
  await vi.waitFor(() => expect(deliver).toHaveBeenCalledTimes(2));
  d.runtime.paused = true;
  engine.observe();
  await vi.waitFor(() => expect(ref.s?.meeting.lines.some((l) => l.status === "paused")).toBe(true));
  late.a.resolve("answer of a");
  late.b.resolve("answer of b");
  await sleep(10);
  d.runtime.paused = false;
  expect(await engine.action({ id: "x1", type: "exclude", agentIds: [b] })).toBe(true);
  engine.observe();
  await vi.waitFor(() => expect(ref.s?.meeting.lines.some((l) => l.author.id === a && l.status === "answered")).toBe(true));
  await sleep(20);
  const line = ref.s?.meeting.lines.find((l) => l.author.id === b && l.replyTo);
  expect(line?.status, "the answer of the excluded member was written").not.toBe("answered");
  expect(j.events.filter((e) => e.type === "answer")).toHaveLength(1);
  engine.dispose();
});
