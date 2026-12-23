import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import type { Directory, WorkItem } from "@contract";
import { useTaskExecution, type ExecutionPorts } from "../ui/web/useExecution";

const dir: Directory = {
  members: [
    { id: "mira", name: "Mira", kind: "agent", role: "First officer", subscriptionId: "sub1" },
    { id: "dev", name: "Dev", kind: "agent", role: "Engineer", subscriptionId: "sub1" },
  ],
  subscriptions: [
    { id: "sub1", name: "Main", ownerId: "dev", provider: "Local", profileId: "p1", machineId: "m1", enabled: true },
  ],
  machines: [{ id: "m1", name: "Host", platform: "darwin", online: true }],
};

function captureHook(tasks: WorkItem[], skillLibrary?: () => readonly { label: string }[]) {
  const chatAt = vi.fn<ExecutionPorts["chatAt"]>(async () => "Done report");
  const ports: ExecutionPorts = {
    backend: () => "/api/chat",
    chatAt,
    activeAccount: (d, m) => d.subscriptions.find((s) => s.id === m?.subscriptionId),
    agentContext: (m) => `Agent: ${m.name}`,
    officer: (d) => d.members.find((m) => m.id === "mira"),
    skillInstructions: async () => "",
    skillLibrary,
    messages: { paused: "paused", cancelled: "cancelled", failed: "failed", unavailable: "unavailable" },
  };
  let api!: ReturnType<typeof useTaskExecution>;
  function Harness() {
    api = useTaskExecution(
      {
        server: { localOwner: true },
        directory: dir,
        purpose: { title: "Ship readiness", result: "Safe launch", tasks },
        paused: false,
      },
      ports,
    );
    return null;
  }
  renderToStaticMarkup(<Harness />);
  return { api, chatAt };
}

describe("useTaskExecution difficulty, criteria, and advisory skills", () => {

  test("ask enriches executor and first officer only when difficulty or criteria are present", async () => {
    const plain: WorkItem = { id: "p1", title: "Plain", detail: "", ownerIds: ["dev"], status: "active" };
    const plainHook = captureHook([plain], () => [{ label: "Data audit" }]);
    await plainHook.api.ask("mira", "Status?", []);
    expect(plainHook.chatAt.mock.calls[0]![2]).not.toContain("Available project skills:");
    expect(plainHook.chatAt.mock.calls[0]![2]).not.toContain("Difficulty:");

    const rated: WorkItem = {
      id: "r1",
      title: "Audit sensors",
      detail: "Full pass",
      ownerIds: ["dev"],
      status: "active",
      difficulty: 6,
      acceptanceCriteria: "Zero gaps",
    };
    const ratedHook = captureHook([rated], () => [{ label: "Sensor diagnostics" }]);
    await ratedHook.api.ask("dev", "What next?", []);
    const devMsg = ratedHook.chatAt.mock.calls[0]![2];
    expect(devMsg).toContain("Difficulty: 6/10");
    expect(devMsg).toContain("Readiness criteria: Zero gaps");
    expect(devMsg).toContain("Sensor diagnostics");

    await ratedHook.api.ask("mira", "Who needs help?", []);
    const miraMsg = ratedHook.chatAt.mock.calls[1]![2];
    expect(miraMsg).toContain("Audit sensors (difficulty 6/10) criteria: Zero gaps");
    expect(miraMsg).toContain("Sensor diagnostics");
    expect(miraMsg).toContain("never assume extra permissions");
  });
});

describe("F91: a chat or a meeting names no task", () => {
  const task: WorkItem = {
    id: "t-repo",
    title: "Fix the build",
    detail: "Make CI green",
    ownerIds: ["dev"],
    status: "active",
    repository: { departmentId: "d1", repositoryId: "site" },
  };

  test("a chat or a meeting with the same agent names no task", async () => {
    const { api, chatAt } = captureHook([task]);
    await api.ask("dev", "How is the build?", []);
    await api.call(
      { id: "sub1", name: "Main", ownerId: "dev", provider: "Local", profileId: "p1", machineId: "m1", enabled: true },
      { id: "dev", name: "Dev", kind: "agent", role: "Engineer", subscriptionId: "sub1" },
      "Meeting turn",
      [],
      "Meeting turn",
      undefined,
      undefined,
      "meeting-1",
    );
    expect(chatAt).toHaveBeenCalledTimes(2);
    for (const sent of chatAt.mock.calls) {
      expect(sent[10]).toBeUndefined();
      expect(sent[11]).toBeUndefined();
    }
  });
});

test("a reply is taken when the list of machines could not be read once while it was made", async () => {
  const machines = dir.machines.map((m) => ({ ...m }));
  const directory: Directory = { ...dir, machines };
  const ports: ExecutionPorts = {
    backend: () => "/api/chat",
    chatAt: async () => {
      machines[0]!.online = false;
      return "Paid reply";
    },
    activeAccount: (d, m) =>
      d.subscriptions.find((s) => s.id === m?.subscriptionId && d.machines.some((h) => h.online && h.id === s.machineId)),
    agentContext: (m) => m.name,
    officer: (d) => d.members.find((m) => m.id === "mira"),
    skillInstructions: async () => "",
    messages: { paused: "paused", cancelled: "cancelled", failed: "failed", unavailable: "unavailable" },
  };
  let api!: ReturnType<typeof useTaskExecution>;
  function Harness() {
    api = useTaskExecution(
      {
        server: { localOwner: true },
        directory,
        purpose: { title: "Ship", tasks: [] },
        paused: false,
      },
      ports,
    );
    return null;
  }
  renderToStaticMarkup(<Harness />);
  await expect(api.ask("dev", "Status?", [])).resolves.toBe("Paid reply");
});
