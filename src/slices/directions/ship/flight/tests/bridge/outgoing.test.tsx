// F08 · the small bridge chat: marks only from what the host told, a saved letter is not sent again, and a letter that
// did not go always says why, in the chat's own words and never as anybody's line.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { dispatchChatReply } from "../../ui/web/bridge/Bridge";
import { Dialog, sendText } from "../../ui/web/bridge/Dialog";
import { tr } from "../../ui/web/bridge/labels";
import { outgoing, refusal, upgraded } from "../../ui/web/bridge/outgoing";
import type { Transcript } from "../../ui/web/bridge/communications";

function log() {
  let lines: Transcript = [{ who: "mira", body: "earlier" }];
  return { lines: () => lines, port: { transcript: () => lines, add: (next: Transcript) => void (lines = next), alive: () => true } };
}

test("read is never taken back to delivered", () => {
  expect(upgraded(undefined, "delivered")).toBe("delivered");
  expect(upgraded("delivered", "read")).toBe("read");
  expect(upgraded("read", "delivered")).toBe("read");
});

test("a receipt told before the reply is on the line when it is put; one told later changes that line only", () => {
  const l = log();
  const out = outgoing(l.port);
  out.told("delivered");
  out.put("hello", { who: "mira", body: "ok" });
  expect(l.lines().map((x) => x.receipt)).toEqual([undefined, "delivered", undefined]);
  out.told("read");
  expect(l.lines().map((x) => x.receipt)).toEqual([undefined, "read", undefined]);
  expect(l.lines()).toHaveLength(3);
});

test("every refusal has words of its own, never the ones that came with the error", () => {
  const refused = (code?: string) => refusal(Object.assign(new Error("server words"), { code }));
  const known = ["media_too_large", "quota_exceeded", "noSubscription", "noAccess", "paused", "unavailable"].map(refused);
  expect(new Set([...known, refused("busy")]).size).toBe(7);
  for (const words of [...known, refused("busy"), refused()]) expect(words).toMatch(/\S/);
  expect(refused()).not.toContain("server words");
});

test("the bridge marks your lines and says Offline as the Communications centre does", () => {
  const out = renderToStaticMarkup(
    createElement(Dialog, {
      mode: "chat",
      change: () => undefined,
      notice: "",
      reply: () => "",
      portrait: "/p.png",
      person: { name: "Мира", role: "Координатор", subscription: "Claude", online: false },
      floating: false,
      greeting: false,
      messages: [
        { who: "me", body: "one", receipt: "delivered" },
        { who: "me", body: "two", receipt: "read" },
        { who: "me", body: "three" },
      ],
      add: () => undefined,
    }),
  );
  expect(out.match(/data-receipt="/g)).toHaveLength(2);
  expect(out).toContain("Delivered");
  expect(out).toContain("Read");
  expect(out).toContain(tr("Не в сети"));
});

test("the send callback is passed on, and a failure is never an agent's words", async () => {
  const told = vi.fn();
  const sender = { name: "Alex", role: "Ops", subscription: "Claude", online: true };
  const base = { activeId: "alex", leadId: "mira", sender, text: "hi", logs: [], order: () => "order", reply: () => "canned" };
  const agentReply = vi.fn(async () => "answer");
  await dispatchChatReply({ ...base, agentReply, told });
  expect(agentReply).toHaveBeenCalledWith("alex", "hi", [], told);
  const officer = vi.fn(async () => "answer");
  await dispatchChatReply({ ...base, activeId: "mira", firstOfficerReply: officer, told });
  expect(officer).toHaveBeenCalledWith("hi", told);
  await expect(Promise.resolve(dispatchChatReply({ ...base, agentReply: () => undefined }))).rejects.toThrow();
});

test("your line stands in the log before the answer comes, once, and the answer follows it", async () => {
  const l = log();
  let answer: (body: string) => void = () => undefined;
  const restore = vi.fn();
  const sent = sendText("hello", () => new Promise<string>((resolve) => (answer = resolve)), { ...l.port, restore });
  expect(l.lines().map((x) => x.body)).toEqual(["earlier", "hello"]);
  answer("ok");
  await sent;
  expect(l.lines().map((x) => x.body)).toEqual(["earlier", "hello", "ok"]);
  expect(restore).not.toHaveBeenCalled();
});

test("a letter that was not saved leaves the log and goes back to the field", async () => {
  const l = log();
  const restore = vi.fn();
  await sendText("hello", () => Promise.reject(new Error("offline")), { ...l.port, restore });
  expect(l.lines().map((x) => x.body)).toEqual(["earlier"]);
  expect(restore).toHaveBeenCalledWith("hello", refusal(new Error("offline")));
});
