// F98: an agent dragged to another computer. The sign-in is carried there by the ship; one that is not carried
// opens the window of the sign-in or of the key over there.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";

const api = vi.fn();
vi.mock("#api", async (original) => ({ ...(await original<object>()), api: (...a: unknown[]) => api(...a), apiCode: (e: { code?: string }) => e?.code }));
const { addComputer, moveAgent } = await import("../ui/web/computerMove");
const { crewCopyFor } = await import("../ui/web/crewCopy");

const agent = (id: string) => ({ id, name: id, kind: "agent" as const, subscriptionId: "s1", machineId: "local" });
/** What the ship answers the page: a code is a refusal. */
const ship = (answer: (path: string) => object) =>
  api.mockImplementation(async (path: string) => {
    const told = answer(path) as { code?: string };
    if (told.code) throw told;
    return told;
  });
beforeEach(() => {
  api.mockReset();
  ship(() => ({ code: "sign-in-stays" }));
});

const record = (provider: string, agents: string[]) =>
  ({
    members: [...agents.map(agent), { id: "captain", name: "Cap", kind: "human" }],
    subscriptions: [{ id: "s1", name: "Main", provider, ownerId: "captain", machineId: "local", profileId: "p1", enabled: true }],
    machines: [
      { id: "local", name: "Ship", platform: "Docker", online: true, ownerId: "captain" },
      { id: "tablet", name: "Tablet", platform: "Docker", online: true, ownerId: "captain" },
    ],
  }) as unknown as Directory;

function move(data: Directory, plus = false, viewer?: string, deleteFails = false) {
  const change = vi.fn<(next: Directory, notice: string) => Promise<boolean>>(async () => true);
  const say = vi.fn<(notice: string) => void>();
  const stay = vi.fn<(notice: string) => void>();
  const onLive = vi.fn();
  const onDeleteSignIn = vi.fn(async () => {
    if (deleteFails) throw new Error("offline");
  });
  const latest = () => ({ data, change, say, stay, onLive, onDeleteSignIn, viewer });
  const io = { latest, words: crewCopyFor("en"), modelReset: "model reset", open: () => true, under: new Set<string>() };
  const done = plus ? addComputer(io, data.subscriptions[0]!, "tablet") : moveAgent(io, data.members[0]!, "tablet");
  return Promise.resolve(done).then(() => ({ change, say, stay, onLive, onDeleteSignIn }));
}

const sent = () => api.mock.calls.map(([path, init]) => [path, JSON.parse((init as { body: string }).body)]);

describe("a move that carries the sign-in", () => {
  it("binds the agent over there and takes the sign-in off the computer nobody works on", async () => {
    ship((path) => (path.endsWith("/sign-in") ? { profileId: "p1" } : {}));
    const { change, stay, onLive, onDeleteSignIn } = await move(record("ChatGPT", ["mira"]));
    expect(sent()).toEqual([
      ["/api/shared/machines/sign-in", { from: "local", to: "tablet", profileId: "p1", last: true }],
    ]);
    expect(onDeleteSignIn).toHaveBeenCalledTimes(1);
    expect(onDeleteSignIn).toHaveBeenCalledWith(expect.objectContaining({ id: "s1", machineId: "local", profileId: "p1" }));
    const [next, said] = change.mock.calls[0]!;
    expect(next.subscriptions).toMatchObject([{ id: "s1", machineId: "tablet", profileId: "p1" }]);
    expect(next.members[0]).toMatchObject({ subscriptionId: "s1", machineId: "tablet" });
    expect(said).toBe("mira now works on Tablet, the Codex subscription moved along");
    expect(stay).toHaveBeenLastCalledWith(said);
    expect(onLive).not.toHaveBeenCalled();
  });

  it("tells the person when removing the old sign-in fails", async () => {
    ship(() => ({ profileId: "p1" }));
    const { say, stay, onDeleteSignIn } = await move(record("ChatGPT", ["mira"]), false, undefined, true);
    expect(onDeleteSignIn).toHaveBeenCalledTimes(1);
    expect(stay).toHaveBeenLastCalledWith("mira now works on Tablet, the Codex subscription moved along");
    expect(say).toHaveBeenCalledWith("The sign-in stayed on Ship: remove it in the settings there");
  });

  it("leaves it where others work and writes one subscription on both computers", async () => {
    ship(() => ({ profileId: "p1" }));
    const { change, onDeleteSignIn } = await move(record("GLM", ["mira", "tom"]));
    expect(sent()).toEqual([["/api/shared/machines/sign-in", { from: "local", to: "tablet", profileId: "p1", last: false }]]);
    expect(onDeleteSignIn).not.toHaveBeenCalled();
    const [next] = change.mock.calls[0]!;
    expect(next.subscriptions.map((s) => [s.machineId, s.group])).toEqual([["local", "s1"], ["tablet", "s1"]]);
  });

  it("asks as one of several once somebody was put onto it while the turn was waited for", async () => {
    const data = record("GLM", ["mira"]);
    const wait = vi.spyOn(globalThis, "setTimeout").mockImplementation(((done: () => void) => (done(), 0)) as never);
    ship(() => {
      if (data.members.length === 3) return { profileId: "p1" };
      data.members.push(agent("tom") as never);
      return { code: "busy" };
    });
    const { change } = await move(data);
    wait.mockRestore();
    expect(sent().map(([, body]) => body.last)).toEqual([true, false]);
    expect(change.mock.calls[0]![0].subscriptions.map((s) => s.machineId)).toEqual(["local", "tablet"]);
  });

  it("leaves it with those put onto it after it was given as nobody's", async () => {
    const data = record("ChatGPT", ["mira"]);
    ship(() => {
      data.members.push(agent("tom") as never);
      return { profileId: "p1" };
    });
    const { change, say, onDeleteSignIn } = await move(data);
    expect(change).not.toHaveBeenCalled();
    expect(sent()).toHaveLength(1);
    expect(onDeleteSignIn).not.toHaveBeenCalled();
    expect(say).toHaveBeenCalledWith("The sign-in did not move to Tablet: the agent stays where it is");
  });

  it("keeps the agent where it is when the computer is not there", async () => {
    ship(() => ({ code: "machine-offline" }));
    const { change, say, onLive } = await move(record("Claude", ["mira"]));
    expect(say).toHaveBeenCalledWith("Tablet is offline: the agent stays where it is");
    expect(change).not.toHaveBeenCalled();
    expect(onLive).not.toHaveBeenCalled();
  });
});

describe("a move of a sign-in that is not carried", () => {
  it("opens the sign-in or the key window there for every kind, for the agent, and writes nothing", async () => {
    for (const provider of ["Claude", "ChatGPT", "Kimi", "Antigravity", "GLM", "API", "Local model"]) {
      const { change, say, onLive } = await move(record(provider, ["mira"]));
      expect(onLive, provider).toHaveBeenCalledTimes(1);
      expect(onLive.mock.calls[0]![2]).toMatchObject({ name: "Main", group: "s1", machineId: "tablet" });
      expect(onLive.mock.calls[0]![3]).toBe("mira");
      expect(say).toHaveBeenCalledWith("This sign-in works on one computer: sign in on Tablet");
      expect(change).not.toHaveBeenCalled();
    }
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
    const { change, stay, onLive, onDeleteSignIn } = await move(data);
    const [next, said] = change.mock.calls[0]!;
    expect(next.subscriptions).toEqual(data.subscriptions);
    expect(next.members[0]).toMatchObject({ subscriptionId: "s2", machineId: "tablet" });
    expect(said).toBe("mira now works on Tablet, the Claude subscription now works on both computers");
    expect(stay).toHaveBeenCalledWith(said);
    expect(onLive).not.toHaveBeenCalled();
    expect(onDeleteSignIn).not.toHaveBeenCalled();
    expect(api).not.toHaveBeenCalled();
  });
});
