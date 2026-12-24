import { describe, expect, it, vi } from "vitest";
import { directScope } from "../../inbox/ui/web";
import { redeliver } from "../ui/web/handover";

describe("the captain's letters handed over again", () => {
  const due = (requestId: string, text = requestId, scope = directScope("u")) => ({ requestId, text, scope });


  it("waiting letters are handed over in one pass under their own ids, each by the way it was sent", () => {
    const calls: unknown[] = [];
    const senders = {
      mission: vi.fn(async (letters: { requestId: string }[]) => void calls.push(["mission", letters.map((l) => l.requestId)])),
      chat: vi.fn(async (letter: { requestId: string }) => void calls.push(["chat", letter.requestId])),
      direct: vi.fn(async (letter: { requestId: string }) => void calls.push(["direct", letter.requestId])),
    };
    const runs = redeliver([due("mission_a"), due("chat_b"), due("mission_c"), due("direct_d"), due("prepare_e")], new Set(), senders);
    expect(runs).toHaveLength(3);
    // Every sender was called before anything was awaited; both mission letters went together.
    expect(calls).toEqual([["mission", ["mission_a", "mission_c"]], ["chat", "chat_b"], ["direct", "direct_d"]]);
  });

  it("a letter this page already handed over is not sent again", () => {
    const senders = { mission: vi.fn(async () => {}), chat: vi.fn(async () => {}), direct: vi.fn(async () => {}) };
    expect(redeliver([due("mission_a"), due("chat_b")], new Set(["mission_a", "chat_b"]), senders)).toEqual([]);
    expect(senders.mission).not.toHaveBeenCalled();
    expect(senders.chat).not.toHaveBeenCalled();
  });
});
