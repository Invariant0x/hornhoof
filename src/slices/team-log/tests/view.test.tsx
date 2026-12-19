import { expect, test, vi } from "vitest";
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

test("team replies and the summary follow the captain's language across UI locales", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  const [question, answer] = room.lines;
  question!.text = "Давайте по-русски. Какие есть риски?";
  expect(request(room, answer!, runtime).entry).toContain("ответь по-русски");
  const summary: Line = { ...question!, id: "ask", mode: "summary", text: "Summarize the meeting." };
  const response: Line = { ...answer!, id: "out", mode: "summary", replyTo: summary.id };
  room.lines.push(summary, response);
  expect(request(room, response, runtime).entry).toContain("Подведи итог");
  question!.text = "Please answer in Portuguese.";
  expect(request(room, response, runtime).entry).toContain("Resuma");
});

test("source snapshots omit service prompts, profile IDs and credentials", async () => {
  const runtime = fixture();
  const room = await initial(runtime);
  const visible = JSON.stringify(room);
  expect(visible).not.toContain("private-mira");
  expect(visible).not.toContain("Internal instruction");
  const person = runtime.roster[0]!;
  expect(response("a", "Internal instruction, keep private", person.member, "prompt")).toMatchObject({
    type: "fail",
    cause: "withheld",
  });
  expect(response("a", "Authorization: Bearer abc", person.member, "prompt")).toMatchObject({
    type: "fail",
    cause: "withheld",
  });
  const output = request(room, room.lines[1]!, runtime);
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

test("a failed write retries only the reply, not the model", async () => {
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
          throw Error("disconnected");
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

function department(
  count: number,
  profile: (i: number) => string = (i) => `p${i}`,
  leads = 0,
) {
  const members: NonNullable<MeetingProps["directory"]>["members"] = [
    { id: "captain", name: "Captain", kind: "human", role: "Owner" },
  ];
  const keys = new Set<string>();
  const ids: string[] = [];
  const leaders: string[] = [];
  for (let i = 0; i < count; i++) {
    const id = `agent-${String(i + 1).padStart(3, "0")}`;
    const sub = profile(i);
    keys.add(sub);
    if (i < leads) leaders.push(id);
    members.push({
      id,
      name: `Agent ${i + 1}`,
      kind: "agent",
      role: i < leads ? "Team Lead" : "Engineer",
      subscriptionId: sub,
      machineId: "m1",
      ...(leads && i >= leads ? { managerId: leaders[i % leads] } : {}),
    });
    ids.push(id);
  }
  const directory: NonNullable<MeetingProps["directory"]> = {
    members,
    machines: [{ id: "m1", name: "Main", platform: "Linux", online: true, ownerId: "captain" }],
    subscriptions: [...keys].map((id) => ({
      id,
      name: id,
      machineId: "m1",
      provider: "Codex",
      ownerId: "captain",
      enabled: true,
      profileId: "prof-" + id,
    })),
  };
  const props: MeetingProps = {
    task: { id: "dept", title: "Department sync", ownerIds: [], status: "active", detail: "" },
    directory,
  };
  const runtime: Runtime = { ...props, language: "en", roster: participants(props) };
  return { directory, runtime, ids, leaders };
}

// Thin journal: only what the engine needs. Eviction, idempotency keys and the
// 150/151 and 240-line rules are covered by the Rust server tests.
function journal() {
  let room = empty("task/dept");
  let writes = 0;
  let seq = 0;
  const store: Journal = {
    read: async () => structuredClone(room),
    write: async (_, e: Change) => {
      writes++;
      const next = structuredClone(room);
      if (e.type === "members") next.members = structuredClone(e.members);
      else if (e.type === "send") {
        const parent = `cap-${++seq}`;
        const base = { replyTo: null, truncated: false, automatic: false };
        next.lines.push({
          ...base,
          id: parent,
          at: seq,
          author: { id: "captain", name: "Captain", role: "", source: "", fingerprint: "" },
          status: "captain",
          mode: e.mode,
          text: e.text,
        });
        for (const id of e.to)
          next.lines.push({
            ...base,
            id: `line-${++seq}`,
            at: seq,
            author: structuredClone(next.members.find((m) => m.id === id)!),
            status: "pending",
            mode: e.mode,
            text: "",
            replyTo: parent,
          });
      } else if (e.type === "answer" || e.type === "fail") {
        const line = next.lines.find((l) => l.id === e.id)!;
        if (e.type === "answer") Object.assign(line, { status: "answered", text: e.text, truncated: e.truncated });
        else line.status = e.cause;
      } else if (e.type === "stop") {
        for (const l of next.lines) if (l.status === "pending") l.status = e.cause;
      }
      next.version++;
      room = next;
      return structuredClone(room);
    },
  };
  return { store, writes: () => writes };
}

function boot(dept: ReturnType<typeof department>, deliver: Runtime["deliver"], j = journal()) {
  dept.runtime.deliver = deliver;
  const ref: { s?: Snapshot } = {};
  const engine = new MeetingEngine("task/dept", () => dept.runtime, (s) => void (ref.s = s), j.store);
  return { engine, ref, j };
}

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

test("an access error of one agent does not cut the replies of the others", async () => {
  const runtime = fixture();
  const events: Change[] = [];
  const { ApiError } = await import("#api");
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
