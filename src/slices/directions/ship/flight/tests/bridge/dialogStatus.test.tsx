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

/** The log's own markup: its lines are divs without divs inside, so the first closing tag after them ends it. */
const logOf = (html: string) => /role="log"[^>]*>((?:<div[^>]*>[^<]*<\/div>)*)<\/div>/.exec(html)?.[1];
const statusOf = (html: string) => /<div[^>]*role="status"[^>]*aria-live="polite"[^>]*>(.*?)<\/div>/.exec(html);

test("the notice of the connection is in a status region and not in the log, which holds only lines of people", () => {
  const html = show(NOTICE);
  const log = logOf(html);
  expect(log).toContain("A question of the captain.");
  expect(log).toContain("An answer of the agent.");
  expect(log).not.toContain(NOTICE);
  expect(log?.match(/<div/g)).toHaveLength(log?.match(/data-who=/g)?.length ?? 0);
  expect(statusOf(html)?.[1]).toBe(`<p>${NOTICE}</p>`);
  expect(statusOf(html)?.[0]).not.toContain("data-who");
  expect(html.split(NOTICE)).toHaveLength(2);
});

test("without a notice the status region stays, empty, so a later status is announced", () => {
  const html = show("");
  expect(statusOf(html)?.[1]).toBe("");
  expect(logOf(html)).toContain("An answer of the agent.");
});
