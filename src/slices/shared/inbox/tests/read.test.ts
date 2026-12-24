import { describe, expect, it, vi } from "vitest";
import { directConversation, freshFor, summarySource, type SummaryPorts } from "../ui/web/read";
import readSrc from "../ui/web/read.ts?raw";

// READ (F08/F54): one summary of unread lines for every screen.

describe("READ: one summary for every screen", () => {
  const ports = () => ({ get: vi.fn(async () => ({ unread: 2 })), post: vi.fn(async () => ({})) }) satisfies SummaryPorts;

  it("one GET per refresh, whatever the number of chats; a read is one POST with the ID unchanged, then one GET", async () => {
    const io = ports();
    const seen = vi.fn();
    const source = summarySource(io, () => "", seen);
    await source.refresh();
    expect(io.get).toHaveBeenCalledTimes(1);
    expect(seen).toHaveBeenLastCalledWith({ unread: 2 });
    await source.read("kai", "A1");
    expect(io.post).toHaveBeenCalledTimes(1);
    expect(io.post).toHaveBeenCalledWith(directConversation("kai"), "A1");
    expect(directConversation("kai")).toBe("direct:kai");
    expect(io.get).toHaveBeenCalledTimes(2);
    source.stop();
  });

  it("the latest line is shown as the host cleans a chat line, under its own id", async () => {
    const seen = vi.fn();
    const latest = { agentId: "kai", id: "A1", body: "Done. [tool]", unread: true };
    const clean = (agentId: string, body: string) => `${agentId}:${body.replace(" [tool]", "")}`;
    await summarySource({ get: async () => ({ unread: 1, latest }), post: async () => ({}) }, clean, seen).refresh();
    expect(seen.mock.lastCall?.[0]).toEqual({ unread: 1, latest: { ...latest, body: "kai:Done." } });
  });

  it("why a letter waits reaches the screen with the summary", async () => {
    const seen = vi.fn();
    const why = { kai: "no_answer" };
    await summarySource({ get: async () => ({ unread: 0, why }), post: async () => ({}) }, () => "", seen).refresh();
    expect(seen).toHaveBeenLastCalledWith({ unread: 0, why });
  });

  it("two summaries in flight: the older answer never overwrites the newer one", async () => {
    const answers: ((value: { unread: number }) => void)[] = [];
    const answer = (i: number, unread: number) => {
      const resolve = answers[i];
      if (!resolve) throw Error(`summary request ${i} was never asked`);
      resolve({ unread });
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
    expect(seen.mock.calls.map((c) => c[0].unread)).toEqual([5]);
  });

  it("after stop (another user, lost rights) nothing old arrives and nothing is marked read", async () => {
    let answer: (value: { unread: number }) => void = () => undefined;
    const post = vi.fn(async () => ({}));
    const seen = vi.fn();
    const source = summarySource({ get: () => new Promise((resolve) => (answer = resolve)), post }, () => "", seen);
    const pending = source.refresh();
    source.stop();
    answer({ unread: 3 });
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

describe("READ: the open dialog takes the newest line", () => {
  it("fresh is the summary's latest line id when it belongs to the open dialog, else nothing", () => {
    const summary = { unread: 1, latest: { agentId: "kai", id: "A7", body: "Done.", unread: true } };
    expect(freshFor(summary, "kai")).toBe("A7");
    expect(freshFor(summary, "mira")).toBeUndefined();
    expect(freshFor({ unread: 0 }, "kai")).toBeUndefined();
    expect(freshFor(undefined, "kai")).toBeUndefined();
    expect(freshFor(summary, undefined)).toBeUndefined();
  });
});
