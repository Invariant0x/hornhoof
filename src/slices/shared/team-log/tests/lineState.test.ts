import { expect, test } from "vitest";
import { lineState } from "../ui/web/lineState";
import type { Line, Meeting, Person } from "../ui/web/meeting";

const person = (id: string, fingerprint = id + "-1"): Person => ({ id, name: id, role: "Member", source: "Claude", fingerprint });
const ask: Line = {
  id: "q", at: 1, author: person("captain"), status: "captain", mode: "chat", text: "Status?", replyTo: null, truncated: false, automatic: false,
};
const reply = (who: Person, status: Line["status"] = "unavailable"): Line => ({
  id: "r-" + who.id, at: 2, author: who, status, mode: "chat", text: "", replyTo: "q", truncated: false, automatic: false,
});
const meeting = (members: Person[], lines: Line[]): Meeting => ({ scope: "project", version: 1, members, lines: [ask, ...lines] });
// The crew as the directory has it: an excluded member stays there with the flag.
const crew = [{ id: "mira" }, { id: "hugo", excluded: { at: 1, by: "captain" } }];

test("an excluded participant's failed reply says they left the crew and offers no retry", () => {
  const hugo = person("hugo"), mira = person("mira");
  const m = meeting([mira, hugo], [reply(hugo), reply(mira)]);
  const roster = [{ id: "mira" }]; // hugo was excluded: he is no longer on the crew
  expect(lineState(m.lines[1]!, m, roster, false, crew)).toEqual({ gone: true, canRetry: false });
  // the others are not touched by it
  expect(lineState(m.lines[2]!, m, roster, false, crew)).toEqual({ gone: false, canRetry: true });
});

test("a failed reply of a participant who is still on the crew keeps its retry", () => {
  const mira = person("mira");
  const m = meeting([mira], [reply(mira)]);
  expect(lineState(m.lines[1]!, m, [{ id: "mira" }], false, crew)).toEqual({ gone: false, canRetry: true });
});

test("answered, declined, withheld, own and pending lines never offer a retry; a reassigned participant stays on the crew", () => {
  const mira = person("mira");
  const m = meeting([mira], [reply(mira, "answered"), reply(mira, "declined"), reply(mira, "withheld")]);
  for (const line of m.lines.slice(1)) expect(lineState(line, m, [{ id: "mira" }], false, crew).canRetry).toBe(false);
  expect(lineState(ask, m, [{ id: "mira" }], false, crew).canRetry).toBe(false);
  expect(lineState(reply(mira, "pending"), m, [{ id: "mira" }], true, crew).canRetry).toBe(false);
  const changed = meeting([person("mira", "mira-0")], [reply(mira)]); // fingerprint changed: reassigned, not gone
  expect(lineState(changed.lines[1]!, changed, [{ id: "mira" }], false, crew)).toEqual({ gone: false, canRetry: false });
});

test("after a reload the excluded participant is no longer a member of the meeting, and the line still says they left the crew", () => {
  const hugo = person("hugo"), mira = person("mira");
  const m = meeting([mira], [reply(hugo)]); // members were pruned with the exclusion
  expect(lineState(m.lines[1]!, m, [{ id: "mira" }], false, crew)).toEqual({ gone: true, canRetry: false });
  // a participant the captain removed from the meeting, still on the crew, is not "gone"
  expect(lineState(m.lines[1]!, m, [{ id: "mira" }, { id: "hugo" }], false, [{ id: "mira" }, { id: "hugo" }])).toEqual({ gone: false, canRetry: false });
});

test("an empty directory (not loaded yet) or a member missing from it is not called excluded, and offers no retry", () => {
  const mira = person("mira");
  const m = meeting([mira], [reply(mira)]);
  expect(lineState(m.lines[1]!, m, [], false, [])).toEqual({ gone: false, canRetry: false });
  expect(lineState(m.lines[1]!, m, [], false, [{ id: "ada" }])).toEqual({ gone: false, canRetry: false });
  // only the explicit flag says they left the crew
  expect(lineState(m.lines[1]!, m, [], false, [{ id: "mira", excluded: { at: 1, by: "captain" } }])).toEqual({ gone: true, canRetry: false });
});
