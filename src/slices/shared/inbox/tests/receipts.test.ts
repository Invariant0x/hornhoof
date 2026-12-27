import { describe, expect, it, vi } from "vitest";
import { directScope } from "../ui/web/prompts";
import { deliverLetter, receiptOfLetter, type InboxForSend, type StoredLetter } from "../ui/web/receipts";

// F08 / F54: what a mark of a chat line proves, and that a saved letter is never sent again.

const scope = directScope("u");
const letter = (id: string, over: Partial<StoredLetter> = {}): StoredLetter => ({
  id,
  requestId: `chat_${id}`,
  sender: { kind: "person", id: "u" },
  scope,
  text: `Message ${id}`,
  receivedAt: "2026-12-21T10:00:00Z",
  deliveryState: "pending",
  agentReceipt: false,
  responseText: null,
  ...over,
});

describe("F08/F54 receipt mapping from real inbox state", () => {
  it("reserves checkmarks for confirmed delivery and shows a clock while the letter waits", () => {
    expect(receiptOfLetter({ deliveryState: "pending", agentReceipt: false, responseText: null })).toBe("deferred");
    for (const deliveryState of ["claimed", "abandoned"]) {
      expect(receiptOfLetter({ deliveryState, agentReceipt: false, responseText: null }), deliveryState).toBeUndefined();
      expect(receiptOfLetter({ deliveryState, agentReceipt: true, responseText: "ignored" }), deliveryState).toBeUndefined();
    }
    expect(receiptOfLetter({ deliveryState: "completed", agentReceipt: false, responseText: "ignored" })).toBeUndefined();
    expect(receiptOfLetter({ deliveryState: "completed", agentReceipt: true, responseText: null })).toBe("delivered");
    expect(receiptOfLetter({ deliveryState: "completed", agentReceipt: true, responseText: "   " })).toBe("delivered");
    expect(receiptOfLetter({ deliveryState: "completed", agentReceipt: true, responseText: "On it." })).toBe("read");
  });

  it("deliverLetter reports read on reply, delivered on empty completion, and never invents marks on queued or failed sends", async () => {
    const told = vi.fn();
    await expect(
      deliverLetter({ recipientId: "mira", requestId: "r1", scope: "direct:u", run: async () => "Reply", told }),
    ).resolves.toBe("Reply");
    expect(told).toHaveBeenLastCalledWith("read");

    told.mockClear();
    await expect(
      deliverLetter({ recipientId: "mira", requestId: "r2", scope: "direct:u", run: async () => "", told }),
    ).resolves.toBe("");
    expect(told).toHaveBeenLastCalledWith("delivered");
  });
});

describe("safe blocked-queue recovery and saved-message preservation", () => {
  it.each([["self"], ["old1", "old2"]])("keeps the saved message and leaves a blocked batch alone (%s)", async (...ids) => {
    const inbox = {
      page: vi.fn(async () => ({ blocked: { reason: "down", letterIds: ids }, letters: [] })),
      abandon: vi.fn(),
      resume: vi.fn(),
    };
    const told = vi.fn();
    const onSaved = vi.fn();
    const run = vi.fn(async () => {
      throw Object.assign(new Error("blocked"), { code: "blocked", queued: true, letterId: "self" });
    });
    await expect(deliverLetter({ recipientId: "mira", requestId: "chat_self", scope, inbox, told, onSaved, run }))
      .rejects.toMatchObject({ saved: true });
    expect(run).toHaveBeenCalledTimes(1);
    expect(inbox.abandon).not.toHaveBeenCalled();
    expect(inbox.resume).not.toHaveBeenCalled();
    expect(told).not.toHaveBeenCalled();
    expect(onSaved).toHaveBeenCalledTimes(1);
  });

  it("a letter the inbox took is saved at once and stays so, once, though its answer and its record are lost", async () => {
    const told = vi.fn();
    const onSaved = vi.fn();
    let lose: (error: Error) => void = () => {};
    const sent = deliverLetter({
      recipientId: "mira", requestId: "chat_taken", scope, told, onSaved,
      inbox: { page: vi.fn(async () => { throw new Error("offline"); }) },
      run: (taken) => {
        taken();
        return new Promise((_, reject) => { lose = reject; });
      },
    }).catch((e: unknown) => e);
    expect(onSaved).toHaveBeenCalledTimes(1);
    lose(new Error("offline"));
    expect(await sent).toMatchObject({ saved: true });
    expect(onSaved).toHaveBeenCalledTimes(1);
    expect(told).not.toHaveBeenCalled();
  });

  it("marks failed-after-save letters as saved: true with the clock, while unsaved failures stay unsaved so text remains in composer", async () => {
    const stored: StoredLetter[] = [letter("l9", { requestId: "chat_saved", deliveryState: "pending" })];
    const inbox: InboxForSend = {
      page: vi.fn(async () => ({ letters: stored })),
    };
    const told = vi.fn();
    const onSaved = vi.fn();
    const savedErr = await deliverLetter({
      recipientId: "kai",
      requestId: "chat_saved",
      scope,
      inbox,
      told,
      onSaved,
      run: async () => {
        throw new Error("provider 500");
      },
    }).catch((e: unknown) => e);
    expect(savedErr).toMatchObject({ saved: true });
    expect(told.mock.calls).toEqual([["deferred"]]);
    expect(onSaved).toHaveBeenCalledTimes(1);

    const unsavedOnSaved = vi.fn();
    const unsavedErr = await deliverLetter({
      recipientId: "kai",
      requestId: "chat_never_reached",
      scope,
      inbox,
      told,
      onSaved: unsavedOnSaved,
      run: async () => {
        throw Object.assign(new Error("network"), { code: "already_attached" });
      },
    }).catch((e: unknown) => e);
    expect(unsavedErr).toMatchObject({ code: "already_attached" });
    expect((unsavedErr as { saved?: unknown }).saved).toBeUndefined();
    expect(unsavedOnSaved).not.toHaveBeenCalled();
    // Still only the one mark of the saved letter.
    expect(told).toHaveBeenCalledTimes(1);
  });
});
