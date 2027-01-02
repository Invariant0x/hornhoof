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
      reply: async () => ({ id: "l", at: 1 }),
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

test("why a letter has the clock is said in the status region, and only while one has it", () => {
  const WHY = "Claude reached the threshold.";
  const dialog = (mark?: "deferred" | "delivered") =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", waitNote: WHY, reply: async () => ({ id: "l", at: 1 }), portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: false,
        mine: { upto: 1, open: mark ? { l: mark } : {} }, messages: [{ who: "me", body: "Hello", id: "l", at: 1 }], add: () => undefined,
      }),
    );
  expect(statusOf(dialog("deferred"))?.[1]).toBe(`<p>${WHY}</p>`);
  expect(dialog("delivered")).not.toContain(WHY);
  expect(dialog()).not.toContain(WHY);
});

test("who does not write to the agent reads the history and gets no message field", () => {
  const dialog = (closed: boolean) =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", closed, reply: async () => ({ id: "l", at: 1 }), portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: false,
        messages: [{ who: "mira", body: "An answer of the agent." }], add: () => undefined,
      }),
    );
  expect(dialog(true)).toContain("An answer of the agent.");
  expect(dialog(true)).not.toMatch(/<form|<textarea/);
  // A letter of several lines is read where it is written.
  expect(dialog(false)).toContain("<textarea");
});

test("running dots show only when the server says the agent is at a letter, not for one just sent", () => {
  const dialog = (writing: boolean) =>
    renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat", change: () => undefined, notice: "", writing, reply: async () => ({ id: "l", at: 1 }), portrait: "/p.png",
        person: { name: "Мира", role: "Координатор", subscription: "Claude", online: true }, floating: false, greeting: true,
        messages: [{ who: "me", body: "Hello" }], add: () => undefined,
      }),
    );
  expect(dialog(true)).toContain("<i></i><i></i><i></i>");
  expect(dialog(false)).not.toContain("<i></i><i></i><i></i>");
});
