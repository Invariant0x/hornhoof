import type { Directory, Member, WorkItem } from "@contract";
import { describe, expect, it } from "vitest";
import { confirmSubscription, staffPlan } from "../../slices/shared/crew/ui/web";
import { emptyBoard, type Purpose } from "../../slices/shared/goals/ui/web";
import { acceptedPlan } from "./acceptPlan";
import previewSrc from "./preview.tsx?raw";

const account = { id: "s", name: "Claude", provider: "Claude", ownerId: "captain", machineId: "local", profileId: "p", enabled: true };
const task = (id: string, extra: Partial<WorkItem> = {}) =>
  ({ id, title: id, status: "active", ownerIds: [], ...extra }) as WorkItem;
const brief = { title: "Plan", result: "Done", tasks: [task("new")], roles: [{ id: "analyst", role: "Analyst", skills: [] }] };

/** The stored records; `meanwhile` happens while the first officer chooses the model. */
function ship() {
  const store = {
    crew: {
      machines: [{ id: "local", name: "Keel", platform: "Docker", online: true, ownerId: "captain" }],
      subscriptions: [account],
      members: [{ id: "mira", kind: "agent", name: "Avery", role: "Coordinator", subscriptionId: "s", machineId: "local" }],
    } as Directory,
    purpose: { title: "Goal", board: emptyBoard(), subgoals: [], tasks: [task("old")] } as Purpose,
  };
  const accept = (meanwhile: () => void) =>
    acceptedPlan(brief, false, {
      staffed: () => staffPlan(store.crew, brief),
      purpose: () => store.purpose,
      changed: "changed",
      hire: async (_team, person: Member) => {
        meanwhile();
        return { ...person, model: "chosen", effort: "high", prompt: "Be brief." };
      },
    });
  return { store, accept };
}

describe("approving a plan writes the records of the end of the hiring, not of the click", () => {
  it("a task finished during the hiring keeps its result", async () => {
    const { store, accept } = ship();
    const done = task("old", { status: "done", output: { agentId: "mira", text: "paid result", at: 1 } });
    const { crew, purpose } = await accept(() => (store.purpose = { ...store.purpose, tasks: [done] }));
    expect(purpose.tasks).toEqual([done, task("new")]);
    expect(crew.members.find((m) => m.id === "analyst")).toMatchObject({ model: "chosen", effort: "high", prompt: "Be brief." });
  });

  it("an agent hired during the hiring stays", async () => {
    const { store, accept } = ship();
    const other = { id: "other", kind: "agent", name: "Nora", role: "Cook", subscriptionId: "s", machineId: "local" } as Member;
    const { crew } = await accept(() => (store.crew = { ...store.crew, members: [...store.crew.members, other] }));
    expect(crew.members.map((m) => m.id)).toEqual(["mira", "other", "analyst"]);
  });

  it("a role somebody took during the hiring refuses the plan, as at the click", async () => {
    const { store, accept } = ship();
    const taken = { id: "analyst", kind: "agent", name: "Nora", role: "Analyst", subscriptionId: "s" } as Member;
    await expect(accept(() => (store.crew = { ...store.crew, members: [...store.crew.members, taken] }))).rejects.toThrow(
      "Duplicate crew member",
    );
  });

  it("a subscription added during a sign-in stays, and the host connects on the crew of now", () => {
    const { store } = ship();
    const other = { ...account, id: "other", name: "Codex", provider: "Codex", profileId: "q" };
    const now = { ...store.crew, subscriptions: [...store.crew.subscriptions, other] };
    const added = confirmSubscription(now, { ...account, id: "n", name: "Second" }, "n", "en").directory;
    expect(added.subscriptions.map((s) => s.id)).toEqual(["s", "other", "n"]);
    expect(previewSrc).toMatch(/confirmSubscription\(hiringTeam\.current, pending\.account/);
    expect(previewSrc).not.toMatch(/pending\.next|next: withNoTelemetry/);
  });
});
