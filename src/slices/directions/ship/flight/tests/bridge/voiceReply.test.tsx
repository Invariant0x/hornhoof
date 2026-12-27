// F08.2 · the small bridge chat's voice reply. The components are stand-ins for the host's: this slice never imports
// the one that records, it only places what it is given.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { BridgeBody } from "@contract";
import { Dialog, sendVoiceReply, showsMicrophone, type DialogVoice, type Mode } from "../../ui/web/bridge/Dialog";
import { tr } from "../../ui/web/bridge/labels";
import type { Transcript } from "../../ui/web/bridge/communications";
import { refusalWords } from "../../../../../shared/team-log/ui/web";

const MARK = "[[hh-file:" + "a".repeat(32) + ":2048:audio%2Fwebm:voice.webm]]";
const person = { name: "Мира", role: "Координатор", subscription: "Claude", online: true };

const voice = (send: DialogVoice["send"] = async () => ({ body: MARK, answer: "ok" })): DialogVoice => ({
  Record: () => createElement("i", { "data-slot": "record" }),
  send,
});
const Body: BridgeBody = ({ body, agentId }) => createElement("b", { "data-slot": "body", "data-agent": agentId }, body.slice(0, 4));

function show(over: { Body?: BridgeBody; voice?: DialogVoice; mode?: Mode; messages?: Transcript } = {}) {
  return renderToStaticMarkup(
    createElement(Dialog, {
      mode: over.mode ?? "chat",
      change: () => undefined,
      notice: "",
      reply: () => "",
      portrait: "/p.png",
      person,
      floating: false,
      greeting: false,
      messages: over.messages ?? [],
      add: () => undefined,
      Body: over.Body,
      agentId: "mira",
      voice: over.voice,
    }),
  );
}

test("an empty field shows the microphone in place of the arrow", () => {
  const out = show({ voice: voice() });
  expect(out).toContain('data-slot="record"');
  expect(out).not.toContain(`aria-label="${tr("Отправить")}"`);
});

test("a blank field counts as empty; any text brings the arrow back", () => {
  const v = voice();
  expect(showsMicrophone(v, true, "")).toBe(true);
  expect(showsMicrophone(v, true, "  \n\t ")).toBe(true);
  expect(showsMicrophone(v, true, "hi")).toBe(false);
  expect(showsMicrophone(v, true, " hi ")).toBe(false);
});

test("a recording not sent yet keeps the recorder in place while text is typed, but not in a folded chat", () => {
  const v = voice();
  expect(showsMicrophone(v, true, "hi", true)).toBe(true);
  expect(showsMicrophone(v, true, "hi", false)).toBe(false);
  expect(showsMicrophone(v, false, "hi", true)).toBe(false);
  expect(showsMicrophone(undefined, true, "hi", true)).toBe(false);
});

test("without voice (a guest, a build without it) the arrow stays whatever the field holds", () => {
  const out = show();
  expect(out).not.toContain('data-slot="record"');
  expect(out).toContain(`aria-label="${tr("Отправить")}"`);
  expect(showsMicrophone(undefined, true, "")).toBe(false);
});

test("a folded or hidden chat does not hold the recorder, so the microphone goes with it", () => {
  for (const mode of ["note", "hidden"] as const) {
    expect(show({ voice: voice(), mode }), mode).not.toContain('data-slot="record"');
  }
  expect(showsMicrophone(voice(), false, "")).toBe(false);
});

test("the lines of both sides go through the host's body, so a recording plays and a file of the agent is drawn", () => {
  const out = show({
    Body,
    messages: [
      { who: "me", body: MARK },
      { who: "me", body: "hello  " },
      { who: "mira", body: MARK },
    ],
  });
  expect(out.match(/data-slot="body"/g)).toHaveLength(3);
  expect(out).toContain('data-agent="mira"');
  const set = show({ messages: [{ who: "mira", body: "**done**" }, { who: "me", body: "`go`" }] });
  expect(set).toContain("<strong>done</strong>");
  expect(set).toContain("<code");
  const plain = show({ messages: [{ who: "mira", body: "Here it is.\n" + MARK }] });
  expect(plain).toContain("voice.webm");
  expect(plain).not.toContain("hh-file");
});

test("the folded card names the files of the last answer instead of their lines", () => {
  const out = show({ mode: "note", messages: [{ who: "mira", body: "Here it is.\n" + MARK }] });
  expect(out).toContain("Here it is.\nvoice.webm");
  expect(out).not.toContain("hh-file");
});

function sink(over: Partial<Parameters<typeof sendVoiceReply>[2]> = {}) {
  let log: Transcript = [{ who: "mira", body: "earlier" }];
  const seen: [string, boolean][] = [];
  return {
    seen,
    log: () => log,
    sink: {
      busy: false,
      transcript: () => log,
      add: (next: Transcript) => void (log = next),
      alive: () => true,
      show: (failure: string, sending: boolean) => void seen.push([failure, sending]),
      ...over,
    },
  };
}

test("a sent recording is one 'me' line with the marker and the reply, and nothing else", async () => {
  const s = sink();
  await sendVoiceReply(voice(), new File(["x"], "v.webm"), s.sink);
  expect(s.log()).toEqual([
    { who: "mira", body: "earlier" },
    { who: "me", body: MARK, at: expect.any(Number) },
    { who: "mira", body: "ok", at: expect.any(Number) },
  ]);
  expect(s.seen).toEqual([["", true], ["", false]]);
});

test("a refusal is thrown on so the recording is kept, the log stays, it is said, and the next try can go", async () => {
  const s = sink();
  const refuse = voice(async () => Promise.reject(new Error("the agent is busy")));
  await expect(sendVoiceReply(refuse, new File(["x"], "v.webm"), s.sink)).rejects.toThrow("busy");
  expect(s.log()).toHaveLength(1);
  expect(s.seen.at(-1)).toEqual([refusalWords(undefined), false]);
  await sendVoiceReply(voice(), new File(["x"], "v.webm"), s.sink);
  expect(s.log()).toHaveLength(3);
});

test("a saved recording counts as given: its line stays without a mark and it is not kept for another try", async () => {
  const s = sink();
  const lost = Object.assign(new Error("lost"), { saved: true, body: MARK });
  await sendVoiceReply(voice(async () => Promise.reject(lost)), new File(["x"], "v.webm"), s.sink);
  expect(s.log()).toEqual([{ who: "mira", body: "earlier" }, { who: "me", body: MARK, at: expect.any(Number) }]);
});

test("while something is being sent a second reply is not started", async () => {
  const send = vi.fn(async () => ({ body: MARK, answer: "ok" }));
  const s = sink({ busy: true });
  await expect(sendVoiceReply(voice(send), new File(["x"], "v.webm"), s.sink)).rejects.toThrow();
  expect(send).not.toHaveBeenCalled();
});

test("a chat that is gone by the time the answer comes is not touched", async () => {
  const s = sink({ alive: () => false });
  await sendVoiceReply(voice(), new File(["x"], "v.webm"), s.sink);
  expect(s.log()).toHaveLength(1);
  expect(s.seen).toEqual([["", true]]);
});
