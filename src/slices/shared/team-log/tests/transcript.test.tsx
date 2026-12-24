import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { Transcript } from "../ui/web/Transcript";
import type { Line, Meeting, Person, Runtime } from "../ui/web/meeting";

const person = (id: string): Person => ({ id, name: id, role: "Member", source: "Claude", fingerprint: id + "-1" });
const ask: Line = {
  id: "q", at: 1, author: person("captain"), status: "captain", mode: "chat", text: "Status?", replyTo: null, truncated: false, automatic: false,
};
const reply = (who: Person): Line => ({
  id: "r-" + who.id, at: 2, author: who, status: "unavailable", mode: "chat", text: "", replyTo: "q", truncated: false, automatic: false,
});

function render(directory: Directory, meeting: Meeting) {
  const runtime: Runtime = { directory, language: "en", roster: [] };
  return renderToStaticMarkup(
    <LocaleProvider>
      <Transcript
        runtime={runtime}
        snapshot={{ meeting, active: new Set(), loaded: true, unsaved: false }}
        locked={false}
        send={() => {}}
        address={() => {}}
      />
    </LocaleProvider>,
  );
}

const agent = (id: string, excluded?: boolean): Directory["members"][number] => ({
  id, name: id, kind: "agent", role: "Member", subscriptionId: id, ...(excluded ? { excluded: { at: 1, by: "captain" } } : {}),
});

test("the name of an excluded participant is plain text, not a button that addresses them", () => {
  const hugo = person("hugo"), mira = person("mira");
  const meeting: Meeting = { scope: "project", version: 1, members: [mira, hugo], lines: [ask, reply(hugo), reply(mira)] };
  const html = render({ members: [agent("mira"), agent("hugo", true)], machines: [], subscriptions: [] }, meeting);
  expect(html).toContain("<strong>hugo</strong>");
  expect(html).not.toMatch(/<button[^>]*title="[^"]*hugo"/);
  // a participant who is still aboard keeps the address button
  expect(html).toMatch(/<button[^>]*title="[^"]*mira"/);
});

test("a file of an agent's line is shown, not its marker", () => {
  const mira = person("mira");
  const text = "Notes\n[[hh-file:" + "a".repeat(32) + ":39:text/markdown:crew-note.md]]";
  const said: Line = { ...reply(mira), status: "answered", text };
  const meeting: Meeting = { scope: "project", version: 1, members: [mira], lines: [ask, said] };
  const html = render({ members: [agent("mira")], machines: [], subscriptions: [] }, meeting);
  expect(html).not.toContain("[[hh-file");
  expect(html).toContain("crew-note.md");
});
