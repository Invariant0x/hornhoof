import { MeetingEngine, empty, type Journal, type Snapshot } from "../ui/web/engine";
import { participants, type Change, type Meeting, type MeetingProps, type Runtime } from "../ui/web/meeting";

export function department(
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
export function journal() {
  const rooms = new Map<string, Meeting>();
  const events: Change[] = [];
  let writes = 0;
  let seq = 0;
  const store: Journal = {
    read: async (scope) => structuredClone(rooms.get(scope) ?? empty(scope)),
    write: async (old, e: Change) => {
      writes++;
      events.push(e);
      const next = structuredClone(rooms.get(old.scope) ?? empty(old.scope));
      if ((e.type === "members" || e.type === "send") && e.request) next.applied = [...(next.applied ?? []), e.request];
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
      rooms.set(old.scope, next);
      return structuredClone(next);
    },
  };
  return { store, writes: () => writes, events, room: (scope: string) => rooms.get(scope) };
}

export function boot(dept: ReturnType<typeof department>, deliver: Runtime["deliver"], j = journal(), scope = "task/dept") {
  dept.runtime.deliver = deliver;
  const ref: { s?: Snapshot } = {};
  const engine = new MeetingEngine(scope, () => dept.runtime, (s) => void (ref.s = s), j.store);
  return { engine, ref, j };
}
