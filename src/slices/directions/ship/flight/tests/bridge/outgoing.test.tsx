// F08 · the small bridge chat: marks only from what the server said, and a letter that did not go always says why, in
// the chat's own words and never as anybody's line.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { dispatchChatReply } from "../../ui/web/bridge/Bridge";
import { Dialog, sendText } from "../../ui/web/bridge/Dialog";
import { tr } from "../../ui/web/bridge/labels";
import { refusalWords } from "../../../../../shared/team-log/ui/web";
import type { Transcript } from "../../ui/web/bridge/communications";

function log() {
  let lines: Transcript = [{ who: "mira", body: "earlier" }];
  return { lines: () => lines, port: { transcript: () => lines, add: (next: Transcript) => void (lines = next), alive: () => true } };
}

const sent = { id: "l1", at: 10 };

test("your lines are marked as the server says, and the bridge says Offline as the Communications centre does", () => {
  const out = renderToStaticMarkup(
    createElement(Dialog, {
      mode: "chat",
      change: () => undefined,
      notice: "",
      reply: async () => sent,
      portrait: "/p.png",
      person: { name: "Мира", role: "Координатор", subscription: "Claude", online: false },
      floating: false,
      greeting: false,
      mine: { upto: 3, open: { b: "delivered", c: "deferred" } },
      messages: [
        { who: "me", body: "one", id: "a", at: 1 },
        { who: "me", body: "two", id: "b", at: 2 },
        { who: "me", body: "three", id: "c", at: 3 },
        { who: "me", body: "newer than what the server said", id: "d", at: 4 },
        { who: "me", body: "on its way", at: 5 },
        { who: "mira", body: "an answer", id: "e", at: 6 },
      ],
      add: () => undefined,
    }),
  );
  const marks = [...out.matchAll(/data-receipt="(\w+)"/g)].map((m) => m[1]);
  expect(marks).toEqual(["read", "delivered", "deferred", "deferred", "deferred"]);
  expect(out).toContain(tr("Не в сети"));
});

test("a failure is never an agent's words", async () => {
  const sender = { name: "Alex", role: "Ops", subscription: "Claude", online: true };
  const base = { activeId: "alex", sender, text: "hi", logs: [] };
  const agentReply = vi.fn(async () => sent);
  expect(await dispatchChatReply({ ...base, agentReply })).toBe(sent);
  expect(agentReply).toHaveBeenCalledWith("alex", "hi", []);
  await expect(dispatchChatReply({ ...base, agentReply: () => undefined })).rejects.toThrow();
});

test("your line stands in the log at once, and gets the letter's id and time when the box takes it", async () => {
  const l = log();
  let take: (letter: typeof sent) => void = () => undefined;
  const restore = vi.fn();
  const going = sendText("hello", () => new Promise<typeof sent>((resolve) => (take = resolve)), { ...l.port, restore });
  expect(l.lines().map((x) => [x.body, x.id])).toEqual([["earlier", undefined], ["hello", undefined]]);
  take(sent);
  await going;
  expect(l.lines()).toHaveLength(2);
  expect(l.lines()[1]).toMatchObject({ body: "hello", id: "l1", at: 10 });
  expect(restore).not.toHaveBeenCalled();
});

test("a letter that was not saved leaves the log and goes back to the field", async () => {
  const l = log();
  const restore = vi.fn();
  await sendText("hello", () => Promise.reject(new Error("offline")), { ...l.port, restore });
  expect(l.lines().map((x) => x.body)).toEqual(["earlier"]);
  expect(restore).toHaveBeenCalledWith("hello", refusalWords(undefined));
});

test("a letter that was not saved goes back to the field although its dialog is closed by then", async () => {
  const l = log();
  const restore = vi.fn();
  await sendText("hello", () => Promise.reject(new Error("offline")), { ...l.port, alive: () => false, restore });
  expect(restore).toHaveBeenCalledWith("hello", refusalWords(undefined));
});

test("the field shows what the bridge kept for this person", () => {
  const out = renderToStaticMarkup(
    createElement(Dialog, {
      mode: "chat",
      change: () => undefined,
      portrait: "",
      greeting: false,
      notice: "",
      reply: async () => sent,
      person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true },
      floating: false,
      messages: [],
      add: () => undefined,
      draft: "half a thought",
    }),
  );
  expect(out).toContain("half a thought</textarea>");
});

test("a log read anew while the letter went is read again, and its line is not written twice", async () => {
  let lines: Transcript = [];
  let reading = 0;
  const reread = vi.fn();
  const port = { transcript: () => lines, add: (next: Transcript) => void (lines = next), alive: () => true, reading: () => reading, reread };
  let take!: (letter: typeof sent) => void;
  const going = sendText("join them", () => new Promise<typeof sent>((resolve) => (take = resolve)), { ...port, restore: () => undefined });
  lines = [{ who: "me", body: "join them", id: "l1", at: 10 }];
  reading += 1;
  take(sent);
  await going;
  expect(lines).toHaveLength(1);
  expect(reread).toHaveBeenCalledOnce();
});
