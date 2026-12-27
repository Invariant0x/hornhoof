import { expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { MAX_LANES, MeetingEngine, empty, type Journal, type Snapshot } from "../ui/web/engine";
import {
  MAX_PARTICIPANTS,
  recipient,
  author,
  participants,
  response,
  type Change,
  type Line,
  type Meeting,
  type Runtime,
  type MeetingProps,
} from "../ui/web/meeting";
import { parseMeetingCommand } from "../ui/web/meetingCommand";
import { request } from "../ui/web/request";
import { boot, department } from "./department";

function fixture() {
  const props: MeetingProps = {
    task: { id: "t", title: "Review", ownerIds: [], status: "active", detail: "" },
    directory: {
      members: [
        { id: "captain", name: "Captain", kind: "human", role: "Owner" },
        ...["mira", "ada"].map((id) => ({
          id,
          name: id,
          kind: "agent" as const,
          role: "Member",
          subscriptionId: id,
          prompt: "Internal instruction, keep private",
        })),
      ],
      machines: [{ id: "local", platform: "Linux", online: true, ownerId: "captain", name: "Main" }],
      subscriptions: ["mira", "ada"].map((id) => ({
        id,
        name: "Account",
        machineId: "local",
        provider: "Provider",
        ownerId: "captain",
        enabled: true,
        profileId: "private-" + id,
      })),
    },
  };
  const runtime: Runtime = { ...props, language: "en", roster: participants(props) };
  return runtime;
}

async function initial(runtime: Runtime) {
  const members = await Promise.all(runtime.roster.map(author));
  const lines: Line[] = [
    {
      id: "q",
      mode: "chat",
      author: { ...members[0]!, id: "captain", name: "Owner" },
      text: "Can we discuss?",
      status: "captain",
      at: 1,
      replyTo: null,
      truncated: false,
      automatic: false,
    },
    {
      id: "a",
      mode: "chat",
      author: members[0]!,
      text: "",
      status: "pending",
      at: 2,
      replyTo: "q",
      truncated: false,
      automatic: false,
    },
  ];
  return { ...empty("task/t"), version: 2, members, lines };
}

test("a summary asks for a summary, and the prompt names no language of its own", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  const [question, answer] = room.lines;
  question!.text = "Давайте по-русски. Какие есть риски?";
  const summary: Line = { ...question!, id: "ask", mode: "summary", text: "Summarize the meeting." };
  const response: Line = { ...answer!, id: "out", mode: "summary", replyTo: summary.id };
  room.lines.push(summary, response);
  expect(request(room, response).entry).toContain("Summarize the discussion");
  expect(request(room, answer!).entry).not.toMatch(/answer in|language/i);
});

test("source snapshots omit service prompts, profile IDs and credentials", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  const visible = JSON.stringify(room);
  expect(visible).not.toContain("private-mira");
  expect(visible).not.toContain("Internal instruction");
  // What an agent says is kept as said.
  expect(response("a", "Authorization: Bearer abc")).toMatchObject({ type: "answer", text: "Authorization: Bearer abc" });
  const output = request(room, room.lines[1]!);
  expect(output.entry).toContain("Can we discuss?");
  expect(output.history).toEqual([]);
  const line: Line = { ...room.lines[1]!, status: "answered", text: "@ada, what do you think?" };
  expect(recipient(room, line, line.text)).toBeUndefined();
  expect(recipient(room, line, { text: line.text, recipientId: "ada" })).toBe("ada");
  expect(
    recipient(room, { ...line, mode: "reply" }, { text: line.text, recipientId: "ada" }),
  ).toBeUndefined();
  expect(recipient(room, line, { text: line.text, recipientId: "unknown" })).toBeUndefined();
  expect(recipient(room, line, { text: line.text, recipientId: "mira" })).toBeUndefined();
  runtime.directory!.machines[0]!.online = false;
  expect(participants(runtime).every((p) => !p.route)).toBe(true);
});

test("restoring a pending line costs nothing, changing profile aborts one explicit retry and ignores a late response", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  let complete!: (text: string) => void;
  const deliver = vi.fn<NonNullable<MeetingProps["deliver"]>>(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  runtime.deliver = deliver;
  runtime.ask = vi.fn();
  const events: string[] = [];
  const store: Journal = {
    read: async () => room,
    write: async (old, event) => {
      events.push(event.type);
      return { ...old, version: old.version + 1 };
    },
  };
  const engine = new MeetingEngine(
    room.scope,
    () => runtime,
    () => {},
    store,
  );
  await engine.load();
  expect(deliver).not.toHaveBeenCalled();
  await engine.send({ type: "retry", id: "a" });
  expect(deliver).toHaveBeenCalledTimes(1);
  expect(deliver.mock.calls[0]![0]).toMatchObject({
    id: "a",
    scope: "task/t",
    recipientId: "mira",
    senderId: "captain",
  });
  runtime.directory!.subscriptions[0]!.profileId = "changed";
  runtime.roster = participants(runtime);
  engine.observe();
  expect(deliver.mock.calls[0]![0].signal?.aborted).toBe(true);
  complete("Late");
  await vi.waitFor(() => expect(events).toEqual(["retry", "fail"]));
  expect(runtime.ask).not.toHaveBeenCalled();
  engine.dispose();
});

test.each([
  ["a failed write", () => new Error("disconnected")],
  ["a write of another window", () => new ApiError(409, "changed")],
])("%s retries only the reply, not the model", async (_, refusal) => {
  const runtime = fixture();
  const room = await initial(runtime);
  runtime.ask = vi.fn().mockResolvedValue("Actual answer");
  let state: Snapshot | undefined;
  let fail = true;
  const store: Journal = {
    read: async () => room,
    write: async (previous, event) => {
      const next: Meeting = { ...previous, version: previous.version + 1 };
      if (event.type === "answer") {
        if (fail) {
          fail = false;
          throw refusal();
        }
        next.lines = previous.lines.map((l) =>
          l.id === event.id ? { ...l, status: "answered", text: event.text } : l,
        );
      }
      return next;
    },
  };
  const engine = new MeetingEngine(
    room.scope,
    () => runtime,
    (s) => {
      state = s;
    },
    store,
  );
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  await vi.waitFor(() => expect(state?.unsaved).toBe(true));
  await engine.load();
  expect(runtime.ask).toHaveBeenCalledOnce();
  expect(state?.meeting.lines[1]?.text).toBe("Actual answer");
  expect(state?.unsaved).toBe(false);
  engine.dispose();
});

test("an answer that came during a pause is written after a failed write, too", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  let answer!: (text: string) => void;
  runtime.ask = vi.fn(() => new Promise<string>((done) => (answer = done)));
  let state: Snapshot | undefined;
  let saved = room;
  let fail = true;
  const store: Journal = {
    read: async () => saved,
    write: async (previous, event) => {
      if (event.type === "answer" && fail) {
        fail = false;
        throw Error("disconnected");
      }
      const status = event.type === "stop" ? "paused" : event.type === "answer" ? "answered" : "pending";
      const text = event.type === "answer" ? event.text : "";
      saved = { ...previous, version: previous.version + 1, lines: previous.lines.map((l) => (l.id === "a" ? { ...l, status, text } : l)) };
      return saved;
    },
  };
  const engine = new MeetingEngine(room.scope, () => runtime, (s) => void (state = s), store);
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  runtime.paused = true;
  engine.observe();
  answer("Paid answer");
  await vi.waitFor(() => expect(state?.meeting.lines[1]?.status).toBe("paused"));
  await new Promise((r) => setTimeout(r, 0));
  runtime.paused = false;
  engine.observe();
  await vi.waitFor(() => expect(state?.unsaved).toBe(true));
  await engine.load();
  expect(state?.meeting.lines[1]?.text).toBe("Paid answer");
  engine.dispose();
});

test("a line that was written though the answer was lost is not written again", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  runtime.ask = vi.fn().mockResolvedValue("Answer");
  let saved = room;
  let lost = true;
  const requests: unknown[] = [];
  const store: Journal = {
    read: async () => saved,
    write: async (previous, event) => {
      if (event.type !== "send") return previous;
      requests.push(event.request);
      saved = { ...previous, version: previous.version + 1, applied: [...(previous.applied ?? []), event.request!] };
      if (lost) {
        lost = false;
        throw Error("disconnected");
      }
      return saved;
    },
  };
  const engine = new MeetingEngine(room.scope, () => runtime, () => {}, store);
  await engine.load();
  const line = { type: "send", mode: "chat", text: "Hello", to: ["mira"] } as const;
  const say = () => engine.send({ ...line, to: [...line.to] });
  expect(await say()).toBe(false);
  await engine.load();
  expect(await say()).toBe(true);
  expect(requests).toHaveLength(1);
  // The same words said once more are another line.
  expect(await say()).toBe(true);
  expect(new Set(requests).size).toBe(2);
  engine.dispose();
});

test("targets all, leaders or specific agents; the 16 cap is gone and 150/151 is reported, never sliced", () => {
  for (const n of [16, 17, MAX_PARTICIPANTS]) {
    const d = department(n, undefined, 4);
    const ok = (initialIds: string[]) => ({ ok: true, command: { kind: "gather", props: { initialIds } } });
    expect(parseMeetingCommand('{"action":"gather","to":"all"}', d.directory)).toEqual(ok(d.ids));
    expect(parseMeetingCommand('{"action":"gather","to":"leaders"}', d.directory)).toEqual(ok(d.leaders));
    const some = d.ids.slice(1, 4);
    expect(parseMeetingCommand(JSON.stringify({ action: "gather", to: some }), d.directory)).toEqual(ok(some));
  }
  const over = department(MAX_PARTICIPANTS + 1);
  const capacity = { ok: false, reason: "capacity" };
  expect(parseMeetingCommand('{"action":"gather","to":"all"}', over.directory)).toEqual(capacity);
  expect(parseMeetingCommand(JSON.stringify({ action: "invite", ids: over.ids }), over.directory)).toEqual(capacity);
  const d = department(17);
  d.directory.subscriptions[0]!.enabled = false;
  const invalid = { ok: false, reason: "invalid" };
  expect(parseMeetingCommand(JSON.stringify({ action: "gather", to: [d.ids[0]] }), d.directory)).toEqual(invalid);
  expect(
    parseMeetingCommand(JSON.stringify({ action: "invite", ids: [d.ids[1], d.ids[1]] }), d.directory),
  ).toEqual(invalid);
});

test("burst: one profile is strictly sequential, at most 4 others run together, exclusion and reload cost nothing", async () => {
  const dept = department(24, (i) => (i < 10 ? "a" : i < 16 ? "b" : `c${i}`), 3);
  const active = new Map<string, number>();
  const peaks = new Map<string, number>();
  let live = 0;
  let peak = 0;
  const deliver = vi.fn(async (m: { recipientId: string }) => {
    const route = dept.runtime.roster.find((p) => p.id === m.recipientId)!.route;
    const n = (active.get(route) ?? 0) + 1;
    active.set(route, n);
    peaks.set(route, Math.max(peaks.get(route) ?? 0, n));
    peak = Math.max(peak, ++live);
    await new Promise((resolve) => setTimeout(resolve, 4));
    live--;
    active.set(route, active.get(route)! - 1);
    return `ok ${m.recipientId}`;
  });
  const { engine, ref, j } = boot(dept, deliver);
  await engine.load();
  expect(await engine.initialize(dept.ids, "Status?", "k1")).toBe(true);
  await vi.waitFor(
    () => {
      expect(ref.s?.active.size).toBe(0);
      expect(ref.s?.meeting.lines.filter((l) => l.status === "answered")).toHaveLength(24);
    },
    { timeout: 5000 },
  );
  for (const p of peaks.values()) expect(p).toBe(1);
  expect(peak).toBeGreaterThan(1);
  expect(peak).toBeLessThanOrEqual(MAX_LANES);
  expect(deliver).toHaveBeenCalledTimes(24);

  expect(await engine.action({ id: "x1", type: "exclude", agentIds: [dept.ids[23]!] })).toBe(true);
  expect(ref.s?.meeting.members).toHaveLength(23);
  expect(ref.s?.meeting.lines.filter((l) => l.status === "answered")).toHaveLength(24);
  engine.dispose();

  const again = boot(dept, deliver, j);
  await again.engine.load();
  expect(again.ref.s?.meeting.lines).toHaveLength(ref.s!.meeting.lines.length);
  expect(deliver).toHaveBeenCalledTimes(24);
  again.engine.dispose();
});

test("refusal or line overflow never makes a hidden paid call or a write, and active work survives", async () => {
  const dept = department(MAX_PARTICIPANTS + 1, () => "p");
  const deliver = vi.fn(() => new Promise<string>(() => {}));
  const { engine, ref, j } = boot(dept, deliver);
  await engine.load();
  expect(await engine.initialize(dept.ids, "Hi", "m1")).toBe(false);
  expect(ref.s?.issue).toBe("capacity");
  expect(j.writes()).toBe(0);
  expect(deliver).not.toHaveBeenCalled();

  const all = dept.ids.slice(0, MAX_PARTICIPANTS);
  expect(await engine.participants(all)).toBe(true);
  expect(await engine.send({ type: "send", mode: "chat", text: "One", to: all })).toBe(true);
  expect(deliver).toHaveBeenCalledTimes(1);
  expect(ref.s?.active.size).toBe(MAX_PARTICIPANTS);
  const writes = j.writes();

  // 151 protected lines + 101 new ones > 240
  expect(await engine.send({ type: "send", mode: "chat", text: "Two", to: all.slice(0, 100) })).toBe(false);
  expect(ref.s?.issue).toBe("capacity");

  // The profile is switched off: the send is refused before the journal and the provider.
  dept.directory.subscriptions[0]!.enabled = false;
  dept.runtime.roster = participants(dept.runtime);
  expect(await engine.send({ type: "send", mode: "chat", text: "Three", to: all.slice(0, 2) })).toBe(false);
  expect(ref.s?.issue).toBe("changed");

  expect(j.writes()).toBe(writes);
  expect(deliver).toHaveBeenCalledTimes(1);
  expect(ref.s?.active.size).toBe(MAX_PARTICIPANTS);
  engine.dispose();
});

async function twoPending(runtime: Runtime) {
  const room = await initial(runtime);
  const second: Line = { ...room.lines[1]!, id: "b", author: room.members[1]!, at: 3 };
  return { ...room, lines: [...room.lines, second] };
}
function memory(events: Change[]): Journal {
  return {
    read: async () => twoPending(fixture()),
    write: async (old, event) => {
      events.push(event);
      const lines = old.lines.map((l) =>
        (event.type === "answer" || event.type === "fail") && l.id === event.id
          ? { ...l, status: event.type === "answer" ? ("answered" as const) : ("unavailable" as const) }
          : l,
      );
      return { ...old, lines, version: old.version + 1 };
    },
  };
}

test("an excluded or reassigned participant stops only their own reply", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  const finish: Record<string, (text: string) => void> = {};
  runtime.deliver = vi.fn(
    (d) =>
      new Promise<string>((resolve) => {
        finish[d.recipientId] = resolve;
      }),
  );
  const engine = new MeetingEngine("task/t", () => runtime, () => {}, memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  await engine.send({ type: "retry", id: "b" });
  runtime.directory!.subscriptions[0]!.profileId = "other";
  runtime.roster = participants(runtime);
  engine.observe();
  const signals = (runtime.deliver as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[0].signal.aborted);
  expect(signals).toEqual([true, false]);
  finish.ada!("Still here");
  await vi.waitFor(() => expect(events.map((e) => e.type)).toContain("answer"));
  expect(events.filter((e) => e.type === "stop")).toEqual([]);
  expect(events.find((e) => e.type === "fail")).toMatchObject({ id: "a", cause: "unavailable" });
  expect(events.find((e) => e.type === "answer")).toMatchObject({ id: "b" });
  engine.dispose();
});

test("a crew member excluded on the server is not a participant and their running reply stops", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  const finish: Record<string, (text: string) => void> = {};
  runtime.deliver = vi.fn(
    (d) =>
      new Promise<string>((resolve) => {
        finish[d.recipientId] = resolve;
      }),
  );
  const engine = new MeetingEngine("task/t", () => runtime, () => {}, memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  await engine.send({ type: "retry", id: "b" });
  const gone = runtime.directory!.members.find((m) => m.id === "mira")!;
  gone.excluded = { at: 1, by: "captain" };
  runtime.roster = participants(runtime);
  expect(runtime.roster.map((p) => p.id)).not.toContain("mira");
  engine.observe();
  const aborted = (runtime.deliver as ReturnType<typeof vi.fn>).mock.calls.filter((c) => c[0].signal.aborted);
  expect(aborted.map((c) => c[0].recipientId)).toEqual(["mira"]);
  await vi.waitFor(() => expect(events.find((e) => e.type === "fail")).toMatchObject({ cause: "unavailable" }));
  finish.ada?.("Still here");
  await vi.waitFor(() => expect(events.map((e) => e.type)).toContain("answer"));
  engine.dispose();
});

test("an access error of one agent does not cut the replies of the others", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  runtime.deliver = vi.fn(async (d) => {
    if (d.recipientId === "mira") throw new ApiError(403, "denied");
    return "Fine";
  });
  const engine = new MeetingEngine("task/t", () => runtime, () => {}, memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  await engine.send({ type: "retry", id: "b" });
  await vi.waitFor(() => expect(events.map((e) => e.type).sort()).toEqual(["answer", "fail", "retry", "retry"]));
  expect(events.some((e) => e.type === "stop")).toBe(false);
  engine.dispose();
});

test("an answer that arrives during a pause is kept and written after the resume without a second call", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  let finish!: (text: string) => void;
  runtime.deliver = vi.fn(() => new Promise<string>((resolve) => (finish = resolve)));
  const engine = new MeetingEngine("task/t", () => runtime, () => {}, memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  runtime.paused = true;
  engine.observe();
  finish("Paid answer");
  await new Promise((r) => setTimeout(r, 20));
  expect(events.map((e) => e.type)).toEqual(["retry", "stop"]);
  runtime.paused = false;
  // An explicit retry right after the resume uses the kept answer and asks nothing.
  await engine.send({ type: "retry", id: "a" });
  await vi.waitFor(() => expect(events.map((e) => e.type)).toEqual(["retry", "stop", "answer"]));
  expect(runtime.deliver).toHaveBeenCalledTimes(1);
  engine.dispose();
});

test("an answer that arrived during a pause is written when the meeting is left before the resume", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  let finish!: (text: string) => void;
  runtime.deliver = vi.fn(() => new Promise<string>((resolve) => (finish = resolve)));
  const engine = new MeetingEngine("task/t", () => runtime, () => {}, memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  runtime.paused = true;
  engine.observe();
  finish("Paid answer");
  await new Promise((r) => setTimeout(r, 20));
  engine.dispose();
  await vi.waitFor(() => expect(events.map((e) => e.type)).toEqual(["retry", "stop", "answer"]));
});

test("a pause while a reply is under way writes one stop, though every render observes the engine", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  let finish!: (text: string) => void;
  runtime.deliver = vi.fn(() => new Promise<string>((resolve) => (finish = resolve)));
  let renders = 0;
  // As the room does: each render observes. The limit keeps a looping engine from hanging the test.
  const engine: MeetingEngine = new MeetingEngine("task/t", () => runtime, () => void (++renders < 50 && engine.observe()), memory(events));
  await engine.load();
  await engine.send({ type: "retry", id: "a" });
  const stops = () => events.filter((e) => e.type === "stop").length;
  const pause = async (paused: boolean) => {
    renders = 0;
    runtime.paused = paused;
    engine.observe();
    await new Promise((r) => setTimeout(r, 20));
  };
  await pause(true);
  expect(stops()).toBe(1);
  // Resumed and asked again while the first call still runs: the next pause stops that line again.
  await pause(false);
  await engine.send({ type: "retry", id: "a" });
  await pause(true);
  expect(stops()).toBe(2);
  finish("Paid answer");
  await new Promise((r) => setTimeout(r, 20));
  await pause(false);
  await vi.waitFor(() => expect(events.at(-1)?.type).toBe("answer"));
  expect(runtime.deliver).toHaveBeenCalledTimes(1);
  engine.dispose();
});
