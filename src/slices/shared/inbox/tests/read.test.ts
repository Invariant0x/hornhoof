import { describe, expect, it, vi } from "vitest";
import { directConversation, follow, freshFor, previewOf, unreadOf, summarySource, type SummaryPorts } from "../ui/web/read";
import readSrc from "../ui/web/read.ts?raw";

// READ (F08/F54): one summary of unread lines for every screen.

describe("READ: one summary for every screen", () => {
  const ports = () => ({ get: vi.fn(async () => ({ unreadBy: { kai: 2 } })), post: vi.fn(async () => ({})) }) satisfies SummaryPorts;

  it("one GET per refresh, whatever the number of chats; a read is one POST with the ID unchanged, then one GET", async () => {
    const io = ports();
    const seen = vi.fn();
    const source = summarySource(io, seen);
    await source.refresh();
    expect(io.get).toHaveBeenCalledTimes(1);
    expect(seen).toHaveBeenLastCalledWith({ unreadBy: { kai: 2 } });
    await source.read("kai", 7);
    expect(io.post).toHaveBeenCalledTimes(1);
    expect(io.post).toHaveBeenCalledWith("kai", 7);
    expect(directConversation("kai")).toBe("direct:kai");
    expect(io.get).toHaveBeenCalledTimes(2);
    await source.read("group:crew", 9);
    expect(io.post).toHaveBeenLastCalledWith("group:crew", 9);
    source.stop();
  });

  it("why a letter waits reaches the screen with the summary", async () => {
    const seen = vi.fn();
    const why = { kai: { why: "sign_in", said: "Please run /login" } };
    await summarySource({ get: async () => ({ why }), post: async () => ({}) }, seen).refresh();
    expect(seen).toHaveBeenLastCalledWith({ unreadBy: {}, why });
  });

  it("two summaries in flight: the older answer never overwrites the newer one", async () => {
    const answers: ((value: { unreadBy: Record<string, number> }) => void)[] = [];
    const answer = (i: number, unread: number) => {
      const resolve = answers[i];
      if (!resolve) throw Error(`summary request ${i} was never asked`);
      resolve({ unreadBy: { kai: unread } });
    };
    const io: SummaryPorts = { get: () => new Promise((resolve) => answers.push(resolve)), post: async () => ({}) };
    const seen = vi.fn();
    const source = summarySource(io, seen);
    const first = source.refresh();
    const second = source.refresh();
    answer(1, 5);
    await second;
    answer(0, 1);
    await first;
    expect(seen.mock.calls.map((c) => c[0].unreadBy.kai)).toEqual([5]);
  });

  it("after stop (another user, lost rights) nothing old arrives and nothing is marked read", async () => {
    let answer: (value: { unreadBy: Record<string, number> }) => void = () => undefined;
    const post = vi.fn(async () => ({}));
    const seen = vi.fn();
    const source = summarySource({ get: () => new Promise((resolve) => (answer = resolve)), post }, seen);
    const pending = source.refresh();
    source.stop();
    answer({ unreadBy: { kai: 3 } });
    await pending;
    await source.read("kai", 7);
    expect(seen).not.toHaveBeenCalled();
    expect(post).not.toHaveBeenCalled();
  });

  it("a held ask names the last revision seen; a fresh one does not", async () => {
    const get = vi.fn(async () => ({ revision: 3 }));
    const source = summarySource({ get, post: async () => ({}) }, () => {});
    await source.refresh(true);
    await source.refresh(true);
    await source.refresh();
    expect(get.mock.calls.map((call) => (call as unknown[])[0])).toEqual([undefined, 3, undefined]);
  });

  it("the summary belongs to one user: a new user starts empty", () => {
    expect(readSrc).toMatch(/setSummary\(undefined\);\s*if \(!enabled\) return;/);
    expect(readSrc).toMatch(/\}, \[enabled, userId\]\);/);
  });
});

it("a mark that did not reach the server says so", async () => {
  const get = async () => ({});
  const lost = summarySource({ get, post: () => Promise.reject(new Error("offline")) }, () => {});
  expect(await lost.read("kai", 7)).toBe(false);
  expect(await summarySource({ get, post: async () => ({}) }, () => {}).read("kai", 7)).toBe(true);
});

describe("READ: the open dialog takes the newest line", () => {
  it("fresh of an open group is its last line, whoever wrote it", () => {
    expect(freshFor({ newest: { "group:crew": "l7" } }, "group:crew")).toBe("l7");
    expect(freshFor({ unreadBy: { "group:crew": 2 } }, "group:crew")).toBeUndefined();
  });

  it("fresh is the summary's latest line id when it belongs to the open dialog, else nothing", () => {
    const from = { kind: "agent", id: "kai", name: "Kai" };
    const summary = { latest: { from, to: ["cap"], id: "A7", text: "Done.", at: 7, read: false } };
    expect(freshFor(summary, "kai")).toBe("A7");
    expect(freshFor(summary, "mira")).toBeUndefined();
    expect(freshFor({}, "kai")).toBeUndefined();
    expect(freshFor(undefined, "kai")).toBeUndefined();
    expect(freshFor(summary, undefined)).toBeUndefined();
    // Another agent spoke last: the unread answer of this one still asks for a load.
    expect(freshFor({ ...summary, unreadBy: { mira: 2 } }, "mira")).toBe("unread:2");
  });
});

it("the number of the tab is the sum of the marks of the listed agents, not of one who is gone", () => {
  const summary = { unreadBy: { mira: 1, kai: 2, gone: 3 } };
  expect(unreadOf(summary, ["mira", "kai", "nora"])).toBe(3);
});

it("a group is added to the tab's number when it has a row, as an agent is", () => {
  const summary = { unreadBy: { mira: 1, gone: 3, "group:crew": 4, "group:later": 2 } };
  expect(unreadOf(summary, ["mira", "group:crew"])).toBe(5);
});

it("the bridge shows the newest answer of an agent, not a letter of a group or of a person", () => {
  const latest = { from: { kind: "agent", id: "kai", name: "Kai" }, to: ["cap"], id: "A7", text: "Done.", at: 7, read: false };
  expect(previewOf({ latest, unreadBy: { kai: 1 } })).toEqual({ agentId: "kai", id: "A7", body: "Done.", unread: true });
  expect(previewOf({ latest })?.unread).toBe(false);
  expect(previewOf({ latest: { ...latest, to: ["group:crew"] } })).toBeUndefined();
  expect(previewOf({ latest: { ...latest, from: { kind: "person", id: "ann", name: "Ann" } } })).toBeUndefined();
});

describe("the summary is asked again at once", () => {
  const asks = async (get: SummaryPorts["get"]) => {
    vi.useFakeTimers();
    const asked = vi.fn(get);
    const source = summarySource({ get: asked, post: async () => ({}) }, () => {});
    const stop = follow(source);
    await vi.advanceTimersByTimeAsync(950);
    stop();
    source.stop();
    vi.useRealTimers();
    return asked.mock.calls.length;
  };

  it("after an answer, and no faster than ten times a second when news keeps coming", async () => {
    expect(await asks(async () => ({ revision: 1 }))).toBe(10);
  });

  it("after a failure it waits", async () => {
    expect(await asks(async () => Promise.reject(new Error("down")))).toBe(1);
  });
});
