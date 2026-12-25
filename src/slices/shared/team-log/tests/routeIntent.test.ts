// What a letter is comes from the action an agent chose, never from its words (F72): {"action":"decision"} asks
// the inbox for the decision route, {"action":"direct","to"} is a clarification to that member. The inbox's route
// is stood in here by its rules (confirmed supervisor, else the acting first officer, else none), since a slice
// does not import another one; the host passes the real one.
import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { chatAnswer, parseChatAction, parseMeetingTurnReply, type ChatPorts, type RouteIntent, type RouteRefusal } from "../ui/web/chatAction";
import { planConsent, type ConsentPorts } from "../ui/web/consentPlan";
import { consentWords } from "../ui/web/words";

const agent = (id: string, managerId?: string): Member => ({ id, name: id.charAt(0).toUpperCase() + id.slice(1), role: "Crew", kind: "agent", subscriptionId: "s-" + id, managerId });
const human = (id: string, name: string): Member => ({ id, name, role: "Supervisor", kind: "human" });
// nav reports to eng, deck to the person Pat; eng and mira have no supervisor; mira is the acting first officer.
const members = [human("captain", "Captain"), human("pat", "Pat"), agent("nav", "eng"), agent("eng"), agent("mira"), agent("deck", "pat"), agent("old")];
const directory: Directory = {
  members,
  machines: [{ id: "m1", name: "Main", platform: "Linux", online: true, ownerId: "captain" }],
  subscriptions: members
    .filter((m) => m.kind === "agent")
    .map((m) => ({ id: "s-" + m.id, name: m.id, machineId: "m1", provider: "Codex", ownerId: "captain", enabled: true, profileId: "p-" + m.id })),
};

type Route = ReturnType<ChatPorts["resolveRecipient"]>;
/** The inbox's rules in small: what it was asked is kept, so a test sees every intent the team log passed. */
function inbox(officer: string | undefined, gone: readonly string[] = []) {
  const asked: (RouteIntent | undefined)[] = [];
  const find = (id?: string) => members.find((m) => m.id === id);
  const resolveRecipient = (_d: Directory, sender: string, intent?: RouteIntent): Route => {
    asked.push(intent);
    if (!intent) return { ok: false, reason: "no_intent" };
    if (intent.kind === "clarification") {
      const to = find(intent.to);
      if (!to) return { ok: false, reason: "recipient_not_found" };
      return gone.includes(to.id) ? { ok: false, reason: "recipient_gone" } : { ok: true, recipient: to };
    }
    const manager = find(find(sender)?.managerId);
    if (manager && !gone.includes(manager.id)) return { ok: true, recipient: manager };
    const acting = find(officer);
    if (acting && acting.id !== sender && !gone.includes(acting.id)) return { ok: true, recipient: acting };
    return { ok: false, reason: "no_route" };
  };
  return { asked, resolveRecipient };
}

const chatPorts = (route: ReturnType<typeof inbox>): ChatPorts => ({
  leaders: () => [],
  isConnectedAgent: (_d, id) => find(id)?.kind === "agent",
  resolveRecipient: route.resolveRecipient,
  parseSchedule: () => ({ matched: false }),
});
const find = (id: string) => members.find((m) => m.id === id);
const decision = (text: string) => JSON.stringify({ action: "decision", text });
const direct = (to: string, text: string) => JSON.stringify({ action: "direct", to, text });
const act = (raw: string, actor: string, route: ReturnType<typeof inbox>) => parseChatAction(raw, directory, actor, "status?", "req", chatPorts(route));

test("a question for a decision goes to the supervisor, without one to the first officer, without both nowhere", () => {
  const route = inbox("mira");
  expect(act(decision("Ship the patch tonight?"), "nav", route)).toEqual({
    kind: "consent",
    proposal: { kind: "direct", id: "req", actorId: "nav", recipientId: "eng", text: "Ship the patch tonight?", intent: { kind: "decision" } },
  });
  expect(act(decision("Ship the patch tonight?"), "eng", route)).toMatchObject({ kind: "consent", proposal: { recipientId: "mira" } });
  expect(route.asked).toEqual([{ kind: "decision" }, { kind: "decision" }]);

  const none = act(decision("Ship the patch tonight?"), "eng", inbox(undefined));
  expect(none).toEqual({ kind: "refused", reason: "no_route" });
  expect(chatAnswer(none, consentWords.ru)).toEqual({ text: consentWords.ru.noRoute });
  expect(consentWords.ru.noRoute).toMatch(/руководител/);
});

test("a decision whose supervisor is a person stays visible in the chat for that person; nothing goes to the first officer", () => {
  const route = inbox("mira");
  const parsed = act(decision("Can we skip the drill?"), "deck", route);
  expect(parsed).toEqual({ kind: "to_person", recipientId: "pat", name: "Pat", text: "Can we skip the drill?" });
  expect(route.asked).toEqual([{ kind: "decision" }]);
  const answer = chatAnswer(parsed, consentWords.ru);
  expect(answer.consent).toBeUndefined();
  expect(answer.text).toBe("Вопрос о решении для Pat\n\nCan we skip the drill?");
  expect(chatAnswer(parsed, consentWords.en).text).toBe("A question for a decision for Pat\n\nCan we skip the drill?");
  expect(chatAnswer(parsed, consentWords["pt-BR"]).text).toBe("Pergunta para decisão de Pat\n\nCan we skip the drill?");
  expect(JSON.stringify(parsed)).not.toContain("mira");
});

test("the word decision, in English or Russian, in the text change nothing: only the action says what the letter is", () => {
  const route = inbox("mira");
  expect(act(direct("eng", "Нужно решение: decision please"), "nav", route)).toMatchObject({ kind: "consent", proposal: { recipientId: "eng" } });
  expect(act("Нужно решение. We need a decision.", "nav", route)).toEqual({ kind: "text", text: "Нужно решение. We need a decision." });
  expect(route.asked).toEqual([{ kind: "clarification", to: "eng" }]);
  // A decision whose text names someone still goes by the route, not to the name.
  expect(act(decision("Clarification for mira: decide this"), "nav", route)).toMatchObject({ proposal: { recipientId: "eng" } });
});

test("a command after words is read and the words stay; a JSON example with words after it is text", () => {
  const route = inbox("mira");
  const said = act(`Checked.\n\n${direct("eng", "Where is the log?")}`, "nav", route);
  expect(said).toMatchObject({ kind: "consent", words: "Checked.", proposal: { recipientId: "eng", text: "Where is the log?" } });
  expect(chatAnswer(said, consentWords.en).text).toBe(`Checked.\n\n${consentWords.en.consentPending}`);
  const fenced = act(`Checked.\n\n\`\`\`json\n${decision("Go?")}\n\`\`\``, "nav", route);
  expect(fenced).toMatchObject({ kind: "consent", words: "Checked." });
  const meeting = parseMeetingTurnReply(`Checked.\n\n${direct("eng", "x")}`, directory, "nav", members, "chat", chatPorts(route));
  expect(meeting).toEqual({ ok: true, reply: { text: "Checked.\n\nx", recipientId: "eng" } });
  const example = `Like this:\n${direct("eng", "x")}\nThat is all.`;
  expect(act(example, "nav", route)).toEqual({ kind: "text", text: example });
});

test("a clarification to a member the crew excluded is refused", () => {
  const route = inbox("mira", ["old"]);
  expect(act(direct("old", "Where is the log?"), "nav", route)).toEqual({ kind: "invalid" });
  expect(route.asked).toEqual([{ kind: "clarification", to: "old" }]);
  const consent: ConsentPorts = { activeAccount: () => ({}), isConnectedAgent: () => true, resolveRecipient: route.resolveRecipient };
  expect(planConsent({ kind: "direct", id: "d", actorId: "nav", recipientId: "old", text: "t" }, directory, [], consent)).toEqual({ kind: "unavailable" });
});

test("the earlier calls ask for a clarification to the named member and behave as before", () => {
  const route = inbox("mira");
  expect(act(direct("mira", "Status?"), "nav", route)).toMatchObject({ kind: "consent", proposal: { kind: "direct", recipientId: "mira" } });
  const participants = [{ id: "mira", name: "Mira" }];
  expect(parseMeetingTurnReply(direct("mira", "Status?"), directory, "nav", participants, "chat", chatPorts(route))).toEqual({
    ok: true,
    reply: { text: "Status?", recipientId: "mira" },
  });
  const consent: ConsentPorts = { activeAccount: () => ({}), isConnectedAgent: () => true, resolveRecipient: route.resolveRecipient };
  expect(planConsent({ kind: "direct", id: "d", actorId: "nav", recipientId: "eng", text: "t" }, directory, [], consent)).toEqual({ kind: "direct", recipientId: "eng" });
  expect(route.asked).toEqual([
    { kind: "clarification", to: "mira" },
    { kind: "clarification", to: "mira" },
    { kind: "clarification", to: "eng" },
  ]);
});

test("in a meeting a decision goes to its route: to that participant if they are in it, else stays text", () => {
  const route = inbox("mira");
  const reply = (actor: string, ids: string[]) =>
    parseMeetingTurnReply(decision("Go or wait?"), directory, actor, ids.map((id) => ({ id, name: id })), "chat", chatPorts(route));
  expect(reply("nav", ["eng", "mira"])).toEqual({ ok: true, reply: { text: "Go or wait?", recipientId: "eng" } });
  expect(reply("nav", ["mira"])).toEqual({ ok: true, reply: "Go or wait?" });
  expect(route.asked).toEqual([{ kind: "decision" }, { kind: "decision" }]);
});

test("refusals have their own words in every language, with the old refusal as the fallback", () => {
  for (const words of [consentWords.en, consentWords.ru, consentWords["pt-BR"]]) {
    for (const reason of ["no_route", "no_intent", "recipient_gone"] satisfies RouteRefusal[]) {
      const text = chatAnswer({ kind: "refused", reason }, words).text;
      expect(text).not.toBe(words.invalidAction);
      expect(text.length).toBeGreaterThan(10);
    }
  }
  expect(chatAnswer({ kind: "refused", reason: "no_route" }, { invalidAction: "old", consentPending: "p" }).text).toBe("old");
});
