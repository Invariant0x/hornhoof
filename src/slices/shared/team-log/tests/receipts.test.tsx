// F08 · the marks of your own letters are the server's: the clock, one mark, two. The chat guesses none.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import { ReceiptMark } from "#controls";
import type { Marks, Sent } from "@contract";
import { Dialog } from "../ui/web/WorkChatDialog";
import { ChatStore, type ChatPorts } from "../ui/web/workChatState";
import { deferred } from "./deferred";

const flush = () => new Promise((r) => setTimeout(r, 0));
const key = "direct:mira";

async function rig(send: ChatPorts["send"]) {
  const store = new ChatStore({ load: async () => [], send, paused: () => false });
  store.open(key);
  await flush();
  return store;
}

const html = (store: ChatStore, mine?: Marks, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Dialog
        open={{ kind: "direct", id: "mira" }}
        contacts={{ mira: { name: "Mira", role: "Officer", online: true, subscription: "Codex" } }}
        store={store}
        mine={mine}
        paused={false}
        groupPaused={false}
        onBack={() => undefined}
        onTerminal={() => undefined}
        onProfile={() => undefined}
      />
    </LocaleProvider>,
  );
const marks = (page: string) => [...page.matchAll(/data-receipt="(\w+)"/g)].map((m) => m[1]);

test("the clock while it is sent and until the server has seen it, then what the server says of it", async () => {
  const gate = deferred<Sent>();
  const store = await rig(() => gate.promise);
  store.draft(key, "hello");
  const going = store.send(key);
  const old: Marks = { upto: 5, open: {} };
  expect(marks(html(store, old))).toEqual(["deferred"]);
  gate.resolve({ id: "l1", at: 10 });
  await going;
  expect(store.thread(key).messages).toEqual([{ who: "me", body: "hello", id: "l1", at: 10 }]);
  expect(marks(html(store, old)), "a summary from before the letter").toEqual(["deferred"]);
  expect(marks(html(store, { upto: 10, open: { l1: "deferred" } }))).toEqual(["deferred"]);
  expect(marks(html(store, { upto: 10, open: { l1: "delivered" } }))).toEqual(["delivered"]);
  expect(marks(html(store, { upto: 12, open: {} }))).toEqual(["read"]);
  expect(marks(html(store)), "nothing said yet").toEqual([]);
});

test("a line just said to a whole group has one mark at once, as it has after the page is opened anew", async () => {
  const store = await rig(async () => ({ id: "l1", at: 1, toAll: true }));
  store.draft(key, "hello all");
  await store.send(key);
  expect(marks(html(store, { upto: 1, open: {} }))).toEqual(["delivered"]);
});

test("the marks have words for a screen reader in three languages", async () => {
  const store = await rig(async () => ({ id: "l1", at: 1 }));
  store.draft(key, "x");
  await store.send(key);
  const read: Marks = { upto: 1, open: {} };
  expect(html(store, { upto: 1, open: { l1: "delivered" } }, "ru")).toContain("Доставлено");
  expect(html(store, read, "ru")).toContain("Прочитано");
  expect(html(store, read, "en")).toContain("Read</span>");
  expect(html(store, read, "pt-BR")).toContain("Lida</span>");
});

test("a failed send gives the text back without telling to send it again", async () => {
  const store = await rig(async () => Promise.reject(new Error("queued")));
  store.draft(key, "hello");
  expect(await store.send(key)).toBe(false);
  expect(store.thread(key).draft).toBe("hello");
  // It says that it did not go, in the chat's own words; it does not ask to send again.
  expect(html(store, undefined, "ru")).toContain("Сообщение не отправлено.");
  expect(html(store, undefined, "ru")).not.toMatch(/отправьте|queued/);
});

test("a refusal of the send says its own words", async () => {
  const store = await rig(async () => Promise.reject(Object.assign(new Error("no"), { code: "unavailable" })));
  store.draft(key, "hello");
  await store.send(key);
  expect(html(store, undefined, "ru")).toContain("Машина или подписка сейчас недоступна.");
});

test("a refusal of the file itself is still said", async () => {
  const store = await rig(async () => Promise.reject(Object.assign(new Error("no"), { code: "already_attached" })));
  store.draft(key, "hello");
  await store.send(key);
  expect(html(store, undefined, "ru")).toContain("Файл уже отправлен с другим сообщением");
});

test("a line said to a whole group is delivered and never read: nobody is told to read it", () => {
  const seen: Marks = { upto: 1, open: {} };
  const mark = (line: object) => marks(renderToStaticMarkup(<LocaleProvider initial="en"><ReceiptMark mine={seen} line={{ id: "g1", at: 1, ...line }} /></LocaleProvider>));
  expect(mark({ toAll: true })).toEqual(["delivered"]);
  expect(mark({})).toEqual(["read"]);
});
