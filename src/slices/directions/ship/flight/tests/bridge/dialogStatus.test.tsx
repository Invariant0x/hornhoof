// F54 J2 · the system's statuses are nobody's line: they stand outside the log of the dialog. A status that appears
// while sending (typing, a refusal) needs a live browser; here the region it appears in and the notice are checked.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Dialog } from "../../ui/web/bridge/Dialog";

const NOTICE = "Model is not ready: connect a subscription.";

const show = (notice: string) =>
  renderToStaticMarkup(
    createElement(Dialog, {
      mode: "chat",
      change: () => undefined,
      notice,
      reply: () => "",
      portrait: "/p.png",
      person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true },
      floating: false,
      greeting: false,
      messages: [
        { who: "me", body: "A question of the captain." },
        { who: "mira", body: "An answer of the agent." },
      ],
      add: () => undefined,
    }),
  );

/** The log's own markup: it ends where the status region begins. */
const logOf = (html: string) => /role="log"[^>]*>(.*?)<\/div><div[^>]*role="status"/.exec(html)?.[1];
const statusOf = (html: string) => /<div[^>]*role="status"[^>]*aria-live="polite"[^>]*>(.*?)<\/div>/.exec(html);

test("the notice of the connection is in a status region and not in the log, which holds only lines of people", () => {
  const html = show(NOTICE);
  const log = logOf(html);
  expect(log).toContain("A question of the captain.");
  expect(log).toContain("An answer of the agent.");
  expect(log).not.toContain(NOTICE);
  expect(log?.match(/data-who=/g)).toHaveLength(2);
  expect(statusOf(html)?.[1]).toBe(`<p>${NOTICE}</p>`);
  expect(statusOf(html)?.[0]).not.toContain("data-who");
  expect(html.split(NOTICE)).toHaveLength(2);
});

test("without a notice the status region stays, empty, so a later status is announced", () => {
  const html = show("");
  expect(statusOf(html)?.[1]).toBe("");
  expect(logOf(html)).toContain("An answer of the agent.");
});

test("why a waiting letter gets no answer is said in the status region, and only while one waits", () => {
  const WHY = "Claude reached the threshold.";
  const dialog = (receipt?: "deferred" | "read") =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", waitNote: WHY, reply: () => "", portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: false,
        messages: [{ who: "me", body: "Hello", ...(receipt ? { receipt } : {}) }], add: () => undefined,
      }),
    );
  expect(statusOf(dialog("deferred"))?.[1]).toBe(`<p>${WHY}</p>`);
  expect(dialog("read")).not.toContain(WHY);
});

test("who does not write to the agent reads the history and gets no message field", () => {
  const dialog = (closed: boolean) =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", closed, reply: () => "", portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: false,
        messages: [{ who: "mira", body: "An answer of the agent." }], add: () => undefined,
      }),
    );
  expect(dialog(true)).toContain("An answer of the agent.");
  expect(dialog(true)).not.toMatch(/<form|<textarea/);
  // A letter of several lines is read where it is written.
  expect(dialog(false)).toContain("<textarea");
});

test("the officer at a turn nobody typed for is seen typing in the empty chat", () => {
  const dialog = (writing: boolean) =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", writing, reply: () => "", portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: true,
        messages: [], add: () => undefined,
      }),
    );
  expect(dialog(true)).toContain("<i></i><i></i><i></i>");
  expect(dialog(false)).not.toContain("<i></i><i></i><i></i>");
});

test("a waiting note that is said elsewhere leaves no empty line and nobody typing", () => {
  const html = renderToStaticMarkup(
    createElement(Dialog, {
      mode: "chat", change: () => undefined, notice: "", waitNote: "", writing: true, reply: () => "", portrait: "/p.png",
      person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: false,
      messages: [{ who: "me", body: "Hello", receipt: "deferred" }], add: () => undefined,
    }),
  );
  expect(html).not.toContain("<i></i><i></i><i></i>");
  expect(statusOf(html)?.[1]).toBe("");
});

test("the seated captain has a portrait card without a conversation or a subscription", () => {
  const card = renderToStaticMarkup(
    createElement(Dialog, {
      readOnly: true,
      mode: "note",
      person: { name: "Ivan", role: "Captain", kind: "human", subscription: "", online: true, image: "/people/ivan.webp" },
      change: () => undefined,
      notice: "",
      reply: () => "",
      portrait: "",
      floating: false,
      greeting: false,
      messages: [{ who: "me", body: "Private text" }],
      add: () => undefined,
    }),
  );
  expect(card).toContain('aria-label="Ivan · Captain"');
  expect(card).toContain('src="/people/ivan.webp"');
  expect(card).not.toMatch(/<form|<textarea|role="log"|Private text/);
});
