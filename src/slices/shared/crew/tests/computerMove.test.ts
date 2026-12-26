// F98: an agent dragged to another computer. What is checked is what is asked of the ship and what is written into the
// record, in that order.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";

const api = vi.fn();
vi.mock("#api", () => ({ api: (...a: unknown[]) => api(...a), apiCode: (e: { code?: string }) => e?.code }));
const { addComputer, moveAgent } = await import("../ui/web/computerMove");
const { crewCopyFor } = await import("../ui/web/crewCopy");
const { availableConnections } = await import("../ui/web/connectionFlow");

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

async function move(data: Directory, kept = true, plus = false, open = true) {
  const change = vi.fn<(next: Directory, notice: string) => Promise<boolean>>(async () => kept);
  const say = vi.fn<(notice: string) => void>();
  const onLive = vi.fn();
  const stay = vi.fn<(notice: string) => void>();
  const io = {
    latest: () => ({ data, change, say, stay, onLive }),
    words: crewCopyFor("en"),
    modelReset: "model reset",
    mark: () => {},
    open: () => open,
  };
  await (plus ? addComputer(io, data.subscriptions[0]!, "tablet") : moveAgent(io, data.members[0]!, "tablet"));
  return { change, say, stay, onLive };
}
const asked = () => api.mock.calls.map(([path]) => path);

describe("a move to another computer", () => {
  beforeEach(() => {
    api.mockReset();
    api.mockResolvedValue({ profileId: "p1" });
  });

  it("takes the subscription along and then takes the old copy off", async () => {
    const { change } = await move(record("Claude", ["mira"]));
    expect(asked()).toEqual(["/api/shared/machines/sign-in", "/api/shared/machines/sign-in/release"]);
    expect(JSON.parse(api.mock.calls[0]![1].body)).toEqual({ from: "local", to: "tablet", profileId: "p1", agent: "mira" });
    const next = change.mock.calls[0]![0];
    expect(next.subscriptions).toEqual([expect.objectContaining({ id: "s1", machineId: "tablet", profileId: "p1" })]);
    expect(next.members[0]).toMatchObject({ subscriptionId: "s1", machineId: "tablet" });
  });

  it("leaves the others where they are with a copy of their own", async () => {
    const { change } = await move(record("Claude", ["mira", "hugo"]));
    expect(asked()).toEqual(["/api/shared/machines/sign-in"]);
    const next = change.mock.calls[0]![0];
    expect(next.subscriptions.map((s) => s.machineId)).toEqual(["local", "tablet"]);
    expect(next.members[0]!.subscriptionId).toBe(next.subscriptions[1]!.id);
    expect(next.members[1]).toMatchObject({ subscriptionId: "s1", machineId: "local" });
  });

  it("says in a sentence who works where now, and what became of the subscription", async () => {
    const alone = await move(record("Claude", ["mira"]));
    expect(alone.change.mock.calls[0]![1]).toBe("mira now works on Tablet, the Claude subscription moved along");
    const shared = await move(record("Claude", ["mira", "hugo"]));
    expect(shared.change.mock.calls[0]![1]).toBe("mira now works on Tablet, the Claude subscription now works on both computers");
  });

  it("keeps that sentence on the screen", async () => {
    const { stay } = await move(record("Claude", ["mira", "hugo"]));
    expect(stay).toHaveBeenCalledWith("mira now works on Tablet, the Claude subscription now works on both computers");
  });

  it("opens the ordinary sign-in for a Codex that others stay on", async () => {
    const { change, onLive } = await move(record("ChatGPT", ["mira", "hugo"]));
    expect(api).not.toHaveBeenCalled();
    expect(change).not.toHaveBeenCalled();
    expect(onLive.mock.calls[0]![2]).toMatchObject({ name: "Main", group: "s1", machineId: "tablet" });
  });

  const guests = (agents: string[]) => {
    const data = record("Claude", agents);
    data.members.push({ id: "guest", name: "Guest", kind: "human" } as never);
    data.machines[1]!.ownerId = "guest";
    return data;
  };

  // Only the computer's side is free: the captain puts an agent anywhere, and the subscription stays the captain's.
  it("takes the captain's own subscription onto another person's computer", async () => {
    for (const agents of [["mira"], ["mira", "hugo"]]) {
      const { change } = await move(guests(agents));
      const next = change.mock.calls[0]![0];
      expect(next.subscriptions.find((s) => s.machineId === "tablet")!.ownerId).toBe("captain");
      expect(availableConnections(next).map((s) => s.machineId)).toContain("tablet");
    }
  });

  it("refuses another person's subscription before anything of the sign-in is carried", async () => {
    const data = guests(["mira"]);
    data.subscriptions[0]!.ownerId = "guest";
    data.machines[0]!.ownerId = "guest";
    const { change, say } = await move(data);
    expect(api).not.toHaveBeenCalled();
    expect(change).not.toHaveBeenCalled();
    expect(say).toHaveBeenCalledWith(expect.stringContaining("belongs to another person"));
  });

  // A reserve stands on the same computer as its subscription, so such a move would never be written.
  it("asks to take the reserve off before anything of the sign-in is carried", async () => {
    for (const [from, reserve] of [["s1", "s2"], ["s2", "s1"]]) {
      api.mockClear();
      const data = record("Claude", ["mira"]);
      data.subscriptions.push({ ...data.subscriptions[0]!, id: "s2", name: "Spare", profileId: "p2" });
      data.subscriptions.find((s) => s.id === from)!.reserveId = reserve;
      const { change, say } = await move(data);
      expect(api).not.toHaveBeenCalled();
      expect(change).not.toHaveBeenCalled();
      expect(say).toHaveBeenCalledWith(expect.stringContaining("reserve"));
    }
  });

  it("keeps the old copy when the record was not written", async () => {
    await move(record("Claude", ["mira"]), false);
    expect(asked()).toEqual(["/api/shared/machines/sign-in"]);
  });

  it("writes nothing once the screen is closed: what it knows of the crew is old by then", async () => {
    for (const plus of [false, true]) {
      const { change } = await move(record("Claude", ["mira"]), true, plus, false);
      expect(change).not.toHaveBeenCalled();
    }
  });

  it("keeps what was changed in the record while the computer was waited for, and makes none of a deleted one", async () => {
    for (const plus of [false, true]) {
      for (const gone of [false, true]) {
        const data = record("Claude", ["mira"]);
        api.mockImplementationOnce(async () => {
          const [first] = data.subscriptions;
          data.subscriptions = gone ? [] : [{ ...first!, name: "Renamed" }];
          return { profileId: "p1" };
        });
        const { change } = await move(data, true, plus);
        if (gone) expect(change).not.toHaveBeenCalled();
        else expect(change.mock.calls[0]![0].subscriptions.at(-1)).toMatchObject({ name: "Renamed", machineId: "tablet" });
      }
    }
  });

  it("binds to a copy that was switched off there as the subscription itself is", async () => {
    const data = record("Claude", ["mira"]);
    data.subscriptions.push({ ...data.subscriptions[0]!, id: "s2", machineId: "tablet", enabled: false });
    const { change } = await move(data);
    expect(change.mock.calls[0]![0].subscriptions).toEqual([expect.objectContaining({ id: "s2", enabled: true })]);
  });

  it("names the old computer when it is the one offline", async () => {
    api.mockRejectedValue({ code: "machine-offline" });
    const data = record("Claude", ["mira"]);
    data.machines[0]!.online = false;
    const { say } = await move(data);
    expect(say).toHaveBeenCalledWith(expect.stringContaining("Ship"));
  });

  it("says that the sign-in stayed when the old computer does not answer", async () => {
    api.mockResolvedValueOnce({ profileId: "p1" }).mockRejectedValueOnce({ code: "machine-offline" });
    const { say } = await move(record("Claude", ["mira"]));
    expect(say).toHaveBeenCalledWith(expect.stringContaining("Ship"));
  });

  it("changes nothing when the ship refuses", async () => {
    api.mockRejectedValue({ code: "machine-offline" });
    const { change, say } = await move(record("Claude", ["mira"]));
    expect(change).not.toHaveBeenCalled();
    expect(say).toHaveBeenCalledTimes(1);
  });

  it("leaves the key at the old computer when the new one got no answer with it", async () => {
    api.mockRejectedValue({ code: "no-connection" });
    const { change, say } = await move(record("OpenAI API", ["mira"]));
    expect(asked()).toEqual(["/api/shared/machines/sign-in"]);
    expect(change).not.toHaveBeenCalled();
    expect(say).toHaveBeenCalledWith(expect.stringContaining("Tablet"));
  });

  it("says that the provider refused the key, not that nothing answered", async () => {
    api.mockRejectedValue({ code: "key-refused" });
    const { say } = await move(record("OpenAI API", ["mira"]));
    expect(say).toHaveBeenCalledWith(expect.stringContaining("did not accept the key"));
  });

  it("F100: a copy left on both computers is one subscription with the one it came from", async () => {
    const { change } = await move(record("Claude", ["mira", "hugo"]));
    expect(change.mock.calls[0]![0].subscriptions).toEqual([
      expect.objectContaining({ id: "s1", group: "s1" }),
      expect.objectContaining({ name: "Main", group: "s1", machineId: "tablet" }),
    ]);
    const alone = await move(record("Claude", ["mira"]));
    expect(alone.change.mock.calls[0]![0].subscriptions[0]).not.toHaveProperty("group");
  });
});

// F100: after the «+» the subscription is on both computers, and a drag between them carries nothing.
describe("a move to a computer that has the subscription already", () => {
  beforeEach(() => api.mockReset());

  const both = (provider: string, agents: string[]) => {
    const data = record(provider, agents);
    data.subscriptions[0]!.group = "s1";
    const there = { ...data.subscriptions[0]!, id: "s2", machineId: "tablet", profileId: "p2", limits: { week: 1 } };
    data.subscriptions.push(there);
    return data;
  };

  it("only binds the agent to the record there while others stay, and leaves both sign-ins", async () => {
    for (const provider of ["Claude", "ChatGPT"]) {
      const data = both(provider, ["mira", "hugo"]);
      const { change, onLive } = await move(data);
      expect(api).not.toHaveBeenCalled();
      expect(onLive).not.toHaveBeenCalled();
      const next = change.mock.calls[0]![0];
      expect(next.subscriptions).toEqual(data.subscriptions);
      expect(next.members[0]).toMatchObject({ subscriptionId: "s2", machineId: "tablet" });
    }
  });

  it("F98: the last agent to leave takes the record and its sign-in, and says where the sums go", async () => {
    const data = both("Claude", ["mira"]);
    data.members.push({ ...agent("gone"), excluded: true } as never);
    const { change } = await move(data);
    const [next, said] = change.mock.calls[0]!;
    expect(next.subscriptions).toEqual([data.subscriptions[1]]);
    expect(next.members.at(-1)).toMatchObject({ subscriptionId: "s2", machineId: "tablet" });
    expect(said).toBe("mira now works on Tablet, the Claude subscription moved along");
    expect(asked()).toEqual(["/api/shared/machines/sign-in/release"]);
    expect(JSON.parse(api.mock.calls[0]![1].body)).toEqual({
      machine: "local",
      profileId: "p1",
      into: { machine: "tablet", profileId: "p2" },
    });
  });

  it("F98: keeps the sign-in that someone still waits for, returns to or needs as a reserve", async () => {
    const spare = { id: "s3", name: "Spare", provider: "Claude", ownerId: "captain", machineId: "local", profileId: "p3" };
    const reasons: ((data: Directory) => void)[] = [
      (data) => Object.assign(data, { hiring: [{ id: "h", person: agent("new"), profileId: "p1" }] }),
      (data) => data.members.push({ ...agent("away"), subscriptionId: "s3", homeSubscriptionId: "s1" } as never),
      (data) => {
        data.subscriptions.push(spare as never);
        data.subscriptions[0]!.reserveId = "s3";
      },
      (data) => data.subscriptions.push({ ...spare, reserveId: "s1" } as never),
      (data) => (data.subscriptions[0]!.ownerId = "guest"),
      // The sign-in over there ran out, or is not known to work: the good one here stays.
      (data) => (data.subscriptions[1]!.limitsState = "signed-out"),
      (data) => (data.subscriptions[1]!.limitsState = "loading"),
      (data) => (data.subscriptions[1]!.limitsState = "error"),
      // Neither a state nor figures: nothing has been read there.
      (data) => delete data.subscriptions[1]!.limits,
    ];
    for (const reason of reasons) {
      api.mockClear();
      const data = both("Claude", ["mira"]);
      reason(data);
      // A record of another person is one subscription with another of the same person only.
      data.subscriptions[1]!.ownerId = data.subscriptions[0]!.ownerId;
      const { change } = await move(data);
      expect(change.mock.calls[0]![0].subscriptions).toEqual(data.subscriptions);
      expect(api).not.toHaveBeenCalled();
    }
  });

  it("F98: a subscription a hire waits for is not carried away from it", async () => {
    for (const provider of ["Claude", "ChatGPT"]) {
      api.mockReset();
      api.mockResolvedValue({ profileId: "p1" });
      const data = record(provider, ["mira"]);
      Object.assign(data, { hiring: [{ id: "h", person: agent("new"), profileId: "p1" }] });
      const { change, onLive } = await move(data);
      if (provider === "ChatGPT") {
        expect(api).not.toHaveBeenCalled();
        expect(onLive).toHaveBeenCalled();
        continue;
      }
      expect(asked()).toEqual(["/api/shared/machines/sign-in"]);
      expect(change.mock.calls[0]![0].subscriptions.map((s) => s.machineId)).toEqual(["local", "tablet"]);
    }
  });

  it("F98: keeps both sign-ins when the record was not written", async () => {
    await move(both("Claude", ["mira"]), false);
    expect(api).not.toHaveBeenCalled();
  });
});

// F100: the «+» of a subscription's row obeys the same rule as a move that leaves the sign-in where it is.
describe("one more computer for a subscription", () => {
  beforeEach(() => {
    api.mockReset();
    api.mockResolvedValue({ profileId: "p1" });
  });

  it("carries a sign-in that may live on two computers, and takes nothing off", async () => {
    const { change, onLive } = await move(record("Claude", ["mira"]), true, true);
    expect(asked()).toEqual(["/api/shared/machines/sign-in"]);
    expect(JSON.parse(api.mock.calls[0]![1].body)).toEqual({ from: "local", to: "tablet", profileId: "p1", agent: "" });
    expect(onLive).not.toHaveBeenCalled();
    const next = change.mock.calls[0]![0];
    expect(next.subscriptions).toEqual([
      expect.objectContaining({ id: "s1", machineId: "local", group: "s1" }),
      expect.objectContaining({ name: "Main", machineId: "tablet", profileId: "p1", group: "s1" }),
    ]);
    expect(next.members[0]).toMatchObject({ subscriptionId: "s1", machineId: "local" });
  });

  it("opens the sign-in window for a client that renews its sign-in", async () => {
    const { change, onLive } = await move(record("ChatGPT", []), true, true);
    expect(api).not.toHaveBeenCalled();
    expect(change).not.toHaveBeenCalled();
    expect(onLive.mock.calls[0]![2]).toMatchObject({ group: "s1", ownerId: "captain", machineId: "tablet" });
  });
});

describe("who moves it", () => {
  beforeEach(() => {
    api.mockReset();
    api.mockResolvedValue({ profileId: "p1" });
  });
  const by = async (viewer: string) => {
    const data = record("Claude", ["mira"]);
    data.members.push({ id: "vasya", name: "Vasya", kind: "human", role: "Member" });
    data.subscriptions[0]!.ownerId = "vasya";
    const say = vi.fn<(notice: string) => void>();
    const io = {
      latest: () => ({ data, change: async () => true, say, stay: vi.fn(), onLive: vi.fn(), viewer }),
      words: crewCopyFor("en"), modelReset: "model reset", mark: () => {}, open: () => true,
    };
    await moveAgent(io, data.members[0]!, "tablet");
    return say;
  };

  it("carries a person's subscription for that person and for nobody else", async () => {
    expect(await by("captain")).toHaveBeenCalledWith(crewCopyFor("en").moveForeign);
    expect(api).not.toHaveBeenCalled();
    await by("vasya");
    expect(asked()[0]).toBe("/api/shared/machines/sign-in");
  });
});
