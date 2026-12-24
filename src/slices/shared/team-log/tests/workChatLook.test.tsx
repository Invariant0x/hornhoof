// Communications looks like Team and Tasks: no box, title or backing of its own, dialogs on the left and the
// conversation on the right, Hornhoof's buttons, and on a narrow screen one pane at a time with a way back. The test
// run does not load CSS (an import of the module gives an empty object), so these checks read the markup.
import { expect, test } from "vitest";
import { focusOrder } from "../ui/web/paneFocus";
import { nextPane } from "../ui/web/workChatState";
import { workChatHtml, workChatProps } from "./workChatRender";

const props = () =>
  workChatProps({
    contacts: {
      mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" },
      ada: { name: "Ada", role: "Engineer", online: false, subscription: "Claude" },
    },
  });
const html = workChatHtml;

test("two columns straight inside the chat, dialogs then the conversation, and no heading or box of the chat's own", () => {
  const out = html(props());
  // The frame holds only the chat; the chat holds the two columns: no wrapper, title or panel around them.
  expect(out).toMatch(/^<div class="[^"]*"><section [^>]*data-pane="list"[^>]*><aside [^>]*data-focus="list"/);
  expect(out).toContain('data-focus="dialog"');
  expect(out.indexOf('data-focus="list"')).toBeLessThan(out.indexOf('data-focus="dialog"'));
  expect(out).not.toMatch(/<h[1-6][\s>]/);
  expect(out).not.toContain("Communications<");
});

test("the actions are Hornhoof's own buttons: connect, terminal and profile, send, back", () => {
  const out = html(props());
  const toned = (label: string) => new RegExp(`<button[^>]*data-tone="[a-z]+"[^>]*aria-label="${label}"|<button[^>]*aria-label="${label}"[^>]*data-tone=`);
  for (const label of ["Terminal", "Profile", "Send", "Back"]) {
    expect(out, label).toMatch(toned(label));
  }
  expect(out.match(/<button[^>]*data-tone="secondary"/g)?.length).toBe(1);
});

test("a narrow screen shows one pane: the list first, a pick opens the conversation, Back returns", () => {
  const out = html(props());
  expect(out).toMatch(/<section [^>]*data-pane="list"/);
  expect(out).toMatch(/<header[^>]*><button[^>]*aria-label="Back"/);
  expect(nextPane("list", "select")).toBe("dialog");
  expect(nextPane("list", "meeting")).toBe("dialog");
  expect(nextPane("dialog", "back")).toBe("list");
});

test("focus follows the pane: the message field (or the header), and back on the list the dialog that was open", () => {
  expect(focusOrder("dialog")[0]).toBe('[data-focus="dialog"] textarea:not(:disabled)');
  expect(focusOrder("dialog")[1]).toBe('[data-focus="dialog"] [tabindex="-1"]');
  expect(focusOrder("list")[0]).toBe('[data-focus="list"] [aria-current="true"]');
  const out = html(props());
  expect(out).toMatch(/<header[^>]*tabindex="-1"/);
  expect(out).toMatch(/aria-current="true"/);
  expect(out).toContain("<textarea");
});

test("a portrait from the crew's 5x5 atlas shows one face, the 3x3 fallback sheet keeps its size, an uploaded photo and initials stay", () => {
  const sheet = "/crew/sheet.png";
  const base = { role: "Engineer", online: true, subscription: "Codex" };
  const out = html(
    workChatProps({
      contacts: {
        lara: { ...base, name: "Lara", image: sheet, position: "75% 25%", avatar: 8 },
        ada: { ...base, name: "Ada", image: "/crew/fallback.png", position: "50% 50%" },
        bob: { ...base, name: "Bob", image: "data:image/png;base64,AAAA" },
        eve: { ...base, name: "Eve" },
      },
      selectedId: "lara",
    }),
  );
  expect(out).toContain("background-position:75% 25%;background-size:500% 500%");
  expect(out).toContain("background-position:50% 50%;background-size:300% 300%");
  expect(out).toContain("background-position:center;background-size:cover");
  expect(out).toMatch(/aria-hidden="true"[^>]*>E</);
});
