// F98: an agent dragged to another computer. Nothing is carried between computers: where the subscription is not
// signed in, the window of the sign-in or of the key opens there.
import { describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";

const api = vi.fn();
vi.mock("#api", async (original) => ({ ...(await original<object>()), api: (...a: unknown[]) => api(...a), apiCode: (e: { code?: string }) => e?.code }));
const { addComputer, moveAgent } = await import("../ui/web/computerMove");
const { crewCopyFor } = await import("../ui/web/crewCopy");

const agent = (id: string) => ({ id, name: id, kind: "agent" as const, subscriptionId: "s1", machineId: "local" });
const record = (provider: string, agents: string[]) =>
  ({
    members: [...agents.map(agent), { id: "captain", name: "Cap", kind: "human" }],
    subscriptions: [{ id: "s1", name: "Main", provider, ownerId: "captain", machineId: "local", profileId: "p1", enabled: true }],
    machines: [
      { id: "local", name: "Ship", platform: "Docker", online: true, ownerId: "captain" },
      { id: "tablet", name: "Tablet", platform: "Docker", online: true, ownerId: "captain" },
    ],
  }) as unknown as Directory;

function move(data: Directory, plus = false, viewer?: string) {
  const change = vi.fn<(next: Directory, notice: string) => Promise<boolean>>(async () => true);
  const say = vi.fn<(notice: string) => void>();
  const stay = vi.fn<(notice: string) => void>();
  const onLive = vi.fn();
  const io = { latest: () => ({ data, change, say, stay, onLive, viewer }), words: crewCopyFor("en"), modelReset: "model reset" };
  const done = plus ? addComputer(io, data.subscriptions[0]!, "tablet") : moveAgent(io, data.members[0]!, "tablet");
  return Promise.resolve(done).then(() => ({ change, say, stay, onLive }));
}

describe("a move to a computer where the subscription is not signed in", () => {
  it("opens the sign-in or the key window there for every kind, for the agent, and writes and asks nothing", async () => {
    for (const provider of ["Claude", "ChatGPT", "Kimi", "Antigravity", "GLM", "API", "Local model"]) {
      const { change, say, onLive } = await move(record(provider, ["mira"]));
      expect(onLive, provider).toHaveBeenCalledTimes(1);
      expect(onLive.mock.calls[0]![2]).toMatchObject({ name: "Main", group: "s1", machineId: "tablet" });
      expect(onLive.mock.calls[0]![3]).toBe("mira");
      expect(say).toHaveBeenCalledWith("This sign-in works on one computer: sign in on Tablet");
      expect(change).not.toHaveBeenCalled();
    }
    expect(api).not.toHaveBeenCalled();
  });

  it("opens it for the «+» of a subscription too, with nobody to move", async () => {
    const { onLive } = await move(record("Claude", []), true);
    expect(onLive.mock.calls[0]![2]).toMatchObject({ group: "s1", ownerId: "captain", machineId: "tablet" });
    expect(onLive.mock.calls[0]![3]).toBeUndefined();
  });

  it("is not opened for another person's subscription, only for its owner", async () => {
    const data = record("Claude", ["mira"]);
    data.members.push({ id: "vasya", name: "Vasya", kind: "human" } as never);
    data.subscriptions[0]!.ownerId = "vasya";
    const captain = await move(data, false, "captain");
    expect(captain.say).toHaveBeenCalledWith(crewCopyFor("en").moveForeign);
    expect(captain.onLive).not.toHaveBeenCalled();
    expect((await move(data, false, "vasya")).onLive).toHaveBeenCalled();
  });
});

describe("a move to a computer that has the subscription already", () => {
  it("binds the agent to the record there and leaves both sign-ins", async () => {
    const data = record("Claude", ["mira"]);
    data.subscriptions[0]!.group = "s1";
    data.subscriptions.push({ ...data.subscriptions[0]!, id: "s2", machineId: "tablet", profileId: "p2" });
    const { change, stay, onLive } = await move(data);
    const [next, said] = change.mock.calls[0]!;
    expect(next.subscriptions).toEqual(data.subscriptions);
    expect(next.members[0]).toMatchObject({ subscriptionId: "s2", machineId: "tablet" });
    expect(said).toBe("mira now works on Tablet, the Claude subscription now works on both computers");
    expect(stay).toHaveBeenCalledWith(said);
    expect(onLive).not.toHaveBeenCalled();
    expect(api).not.toHaveBeenCalled();
  });
});
