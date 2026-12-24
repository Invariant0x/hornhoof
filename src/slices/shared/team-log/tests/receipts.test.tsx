// F08 · one mark when your letter was delivered, two when the agent read it, none before; only what the host told.
// The chat says nothing about queues or sending again, loses nothing and sends nothing twice.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import type { Receipt } from "@contract";
import { marker, type MediaPorts } from "../ui/web/attachments";
import type { Meeting, Person, Runtime } from "../ui/web/meeting";
import { Transcript } from "../ui/web/Transcript";
import { Dialog } from "../ui/web/WorkChatDialog";
import { ChatStore, type ChatPorts, type Line } from "../ui/web/workChatState";
import { deferred } from "./deferred";

const flush = () => new Promise((r) => setTimeout(r, 0));
const key = "direct:mira";
const saved = () => Object.assign(new Error("the reply was lost"), { saved: true });
const done = { id: "a".repeat(32), name: "voice.webm", type: "audio/webm", size: 3 };
const media: MediaPorts = { upload: async () => done, remove: async () => undefined, url: () => "/f", maxBytes: 10 };

async function rig(send: ChatPorts["send"]) {
  const store = new ChatStore({ load: async () => [], send, paused: () => false, media: () => media });
  store.open(key);
  await flush();
  return store;
}

/** A send that waits, with what it was told to report with. */
async function waiting() {
  const gate = deferred<Line[]>();
  let told: (r: Receipt) => void = () => undefined;
  const store = await rig((...args) => {
    told = args[4] ?? told;
    return gate.promise;
  });
  store.draft(key, "hello");
  const going = store.send(key);
  return { store, gate, going, told: (r: Receipt) => told(r) };
}
const receipts = (store: ChatStore) => (store.thread(key).messages ?? []).map((m) => ("receipt" in m ? m.receipt : undefined));

test("a line has no mark until the host tells one, and read is never taken back to delivered", async () => {
  const w = await waiting();
  expect(receipts(w.store)).toEqual([undefined]);
  w.told("delivered");
  expect(receipts(w.store)).toEqual(["delivered"]);
  w.told("read");
  w.told("delivered");
  expect(receipts(w.store)).toEqual(["read"]);
  w.gate.resolve([{ who: "mira", body: "ok" }]);
  await w.going;
  expect(receipts(w.store), "an answer is no receipt of its own").toEqual(["read", undefined]);
});

test("a receipt goes to the line it was sent for, also when it comes after the answer", async () => {
  let tell: ((r: Receipt) => void)[] = [];
  const store = await rig(async (...args) => {
    if (args[4]) tell.push(args[4]);
    return [];
  });
  for (const text of ["one", "two"]) {
    store.draft(key, text);
    await store.send(key);
  }
  expect(receipts(store)).toEqual([undefined, undefined]);
  tell[0]?.("read");
  expect(receipts(store)).toEqual(["read", undefined]);
});

test("a saved letter stays without a mark: nothing returns to the composer and nothing can be sent again", async () => {
  const send = vi.fn<ChatPorts["send"]>(async () => Promise.reject(saved()));
  const store = await rig(send);
  await store.attach(key, new File([], "v"));
  store.draft(key, "hello");
  expect(await store.send(key)).toBe(true);
  const t = store.thread(key);
  expect([t.draft, t.files, t.sending, t.error]).toEqual(["", [], false, undefined]);
  expect(t.messages).toHaveLength(1);
  expect(store.canSend(key)).toBe(false);
  await store.sendVoice(key, new File([new Uint8Array(3)], "voice.webm"));
  expect(store.thread(key).messages?.at(-1)).toEqual({ who: "me", body: marker(done), at: expect.any(Number) });
  expect(send).toHaveBeenCalledTimes(2);
});

const html = (store: ChatStore, language: Language) =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Dialog
        open={{ kind: "direct", id: "mira" }}
        contacts={{ mira: { name: "Mira", role: "Officer", online: true, subscription: "Codex" } }}
        store={store}
        paused={false}
        onBack={vi.fn()}
        onTerminal={vi.fn()}
        onProfile={vi.fn()}
      />
    </LocaleProvider>,
  );

test("the dialog shows one or two marks with words for a screen reader, and no words about sending", async () => {
  const w = await waiting();
  expect(html(w.store, "ru")).not.toMatch(/Отправляю|data-receipt/);
  w.told("delivered");
  expect(html(w.store, "ru")).toMatch(/data-receipt="delivered"[\s\S]*Доставлено/);
  w.told("read");
  expect(html(w.store, "ru")).toMatch(/data-receipt="read"[\s\S]*Прочитано/);
  expect(html(w.store, "en")).toContain("Read</span>");
  expect(html(w.store, "pt-BR")).toContain("Lida</span>");
});

test("a failed send gives the text back without telling to send it again", async () => {
  const store = await rig(async () => Promise.reject(new Error("queued")));
  store.draft(key, "hello");
  expect(await store.send(key)).toBe(false);
  expect(store.thread(key).draft).toBe("hello");
  // It says that it did not go, in the chat's own words; it does not ask to send again.
  expect(html(store, "ru")).toContain("Сообщение не отправлено.");
  expect(html(store, "ru")).not.toMatch(/отправьте|queued/);
});

test("a refusal of the send says its own words", async () => {
  const store = await rig(async () => Promise.reject(Object.assign(new Error("no"), { code: "unavailable" })));
  store.draft(key, "hello");
  await store.send(key);
  expect(html(store, "ru")).toContain("Машина или подписка сейчас недоступна.");
});

test("a refusal of the file itself is still said", async () => {
  const store = await rig(async () => Promise.reject(Object.assign(new Error("no"), { code: "already_attached" })));
  store.draft(key, "hello");
  await store.send(key);
  expect(html(store, "ru")).toContain("Файл уже отправлен с другим сообщением");
});

const person = (id: string): Person => ({ id, name: id, role: "Member", source: "Claude", fingerprint: id + "-1" });
const line = (id: string, who: string, status: Meeting["lines"][number]["status"], replyTo: string | null) => ({
  id, at: 1, author: person(who), status, mode: "chat" as const, text: id, replyTo, truncated: false, automatic: false,
});
function meetingHtml(lines: Meeting["lines"]) {
  const meeting: Meeting = { scope: "project", version: 1, members: [person("mira")], lines };
  const runtime: Runtime = { directory: { members: [], machines: [], subscriptions: [] }, language: "en", roster: [] };
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Transcript runtime={runtime} snapshot={{ meeting, active: new Set(), loaded: true, unsaved: false }} locked={false} send={() => {}} address={() => {}} />
    </LocaleProvider>,
  );
}

test("in a meeting the captain's line is read only when every addressee answered; one mark is never made up", () => {
  const asked = line("q", "captain", "captain", null);
  const both = [asked, line("a", "mira", "answered", "q"), line("b", "lev", "answered", "q")];
  expect(meetingHtml(both).match(/data-receipt="read"/g)).toHaveLength(1);
  expect(meetingHtml([asked, both[1]!, line("b", "lev", "pending", "q")])).not.toContain("data-receipt");
  expect(meetingHtml([asked])).not.toContain("data-receipt");
});
