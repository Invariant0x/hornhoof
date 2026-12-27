import { describe, expect, it, vi } from "vitest";
import { directConversation, freshFor, unreadOf, summarySource, type SummaryPorts } from "../ui/web/read";
import readSrc from "../ui/web/read.ts?raw";

// READ (F08/F54): one summary of unread lines for every screen.

describe("READ: one summary for every screen", () => {
  const ports = () => ({ get: vi.fn(async () => ({ unreadBy: { kai: 2 } })), post: vi.fn(async () => ({})) }) satisfies SummaryPorts;

  it("one GET per refresh, whatever the number of chats; a read is one POST with the ID unchanged, then one GET", async () => {
    const io = ports();
    const seen = vi.fn();
    const source = summarySource(io, () => "", seen);
    await source.refresh();
    expect(io.get).toHaveBeenCalledTimes(1);
    expect(seen).toHaveBeenLastCalledWith({ unreadBy: { kai: 2 } });
    await source.read("kai", "A1");
    expect(io.post).toHaveBeenCalledTimes(1);
    expect(io.post).toHaveBeenCalledWith(directConversation("kai"), "A1");
    expect(directConversation("kai")).toBe("direct:kai");
    expect(io.get).toHaveBeenCalledTimes(2);
    await source.read("group:crew", "g-2");
    expect(io.post).toHaveBeenLastCalledWith("group:crew", "g-2");
    source.stop();
  });

  it("the latest line is shown as the host cleans a chat line, under its own id", async () => {
    const seen = vi.fn();
    const latest = { agentId: "kai", id: "A1", body: "Done. [tool]", unread: true };
    const clean = (agentId: string, body: string) => `${agentId}:${body.replace(" [tool]", "")}`;
    await summarySource({ get: async () => ({ unreadBy: { kai: 1 }, latest }), post: async () => ({}) }, clean, seen).refresh();
    expect(seen.mock.lastCall?.[0]).toEqual({ unreadBy: { kai: 1 }, latest: { ...latest, body: "kai:Done." } });
  });

  it("why a letter waits reaches the screen with the summary", async () => {
    const seen = vi.fn();
    const why = { kai: "no_answer" };
    await summarySource({ get: async () => ({ why }), post: async () => ({}) }, () => "", seen).refresh();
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
    const source = summarySource(io, () => "", seen);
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
    const source = summarySource({ get: () => new Promise((resolve) => (answer = resolve)), post }, () => "", seen);
    const pending = source.refresh();
    source.stop();
    answer({ unreadBy: { kai: 3 } });
    await pending;
    await source.read("kai", "A1");
    expect(seen).not.toHaveBeenCalled();
    expect(post).not.toHaveBeenCalled();
  });

  it("the summary belongs to one user: a new user starts empty", () => {
    expect(readSrc).toMatch(/setSummary\(undefined\);\s*if \(!enabled\) return;/);
    expect(readSrc).toMatch(/\}, \[enabled, userId\]\);/);
  });
});

it("a mark that did not reach the server says so", async () => {
  const get = async () => ({});
  const lost = summarySource({ get, post: () => Promise.reject(new Error("offline")) }, (_, body) => body, () => {});
  expect(await lost.read("kai", "A7")).toBe(false);
  expect(await summarySource({ get, post: async () => ({}) }, (_, body) => body, () => {}).read("kai", "A7")).toBe(true);
});

describe("READ: the open dialog takes the newest line", () => {
  it("fresh is the summary's latest line id when it belongs to the open dialog, else nothing", () => {
    const summary = { latest: { agentId: "kai", id: "A7", body: "Done.", unread: true } };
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
