// A question for a decision is confirmed for the recipient the captain was shown. On confirmation the route is
// asked again for a decision; if it now ends elsewhere, nothing is sent to either, and a new confirmation is needed.
// A clarification is confirmed as before. A stored proposal that is not whole is refused, never thrown on.
import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { parseChatAction, type ChatPorts, type PendingConsent, type RouteIntent } from "../ui/web/chatAction";
import { planConsent, refusalText, type ConsentPorts } from "../ui/web/consentPlan";
import { consentWords } from "../ui/web/words";

const agent = (id: string, managerId?: string): Member => ({ id, name: id, role: "Crew", kind: "agent", subscriptionId: "s-" + id, managerId });
const out = { at: 1, by: "captain" };
// nav reports to eng; mira is the acting first officer.
const crew = (change: (m: Member) => Member = (m) => m): Directory => {
  const members = [agent("nav", "eng"), agent("eng"), agent("mira"), agent("deck")].map(change);
  return {
    members,
    machines: [{ id: "m1", name: "Main", platform: "Linux", online: true, ownerId: "captain" }],
    subscriptions: members.map((m) => ({ id: "s-" + m.id, name: m.id, machineId: "m1", provider: "Codex", ownerId: "captain", enabled: true, profileId: "p-" + m.id })),
  };
};

type Route = ReturnType<ConsentPorts["resolveRecipient"]>;
/** The inbox's rules in small, over the directory it is given: excluded members take nothing. */
function inbox() {
  const asked: (RouteIntent | undefined)[] = [];
  const resolveRecipient = (d: Directory, sender: string, intent?: RouteIntent): Route => {
    asked.push(intent);
    const find = (id?: string) => d.members.find((m) => m.id === id);
    if (!intent) return { ok: false, reason: "no_intent" };
    if (intent.kind === "clarification") {
      const to = find(intent.to);
      if (!to) return { ok: false, reason: "recipient_not_found" };
      return to.excluded ? { ok: false, reason: "recipient_gone" } : { ok: true, mode: "direct", recipient: to };
    }
    const manager = find(find(sender)?.managerId);
    if (manager && !manager.excluded) return { ok: true, mode: "manager", recipient: manager };
    const mira = find("mira");
    if (mira && !mira.excluded && sender !== "mira") return { ok: true, mode: "first-officer", recipient: mira };
    return { ok: false, reason: "no_route" };
  };
  const consent: ConsentPorts = { activeAccount: (_d, m) => (m && !m.excluded ? {} : undefined), isConnectedAgent: () => true, resolveRecipient };
  const chat: ChatPorts = { leaders: () => [], isConnectedAgent: () => true, resolveRecipient, parseSchedule: () => ({ matched: false }) };
  return { asked, consent, chat };
}

/** The proposal the captain is shown: nav asks for a decision while eng is nav's supervisor. */
function proposed(route: ReturnType<typeof inbox>): PendingConsent {
  const parsed = parseChatAction(JSON.stringify({ action: "decision", text: "Go tonight?" }), crew(), "nav", "status?", "req", route.chat);
  if (parsed.kind !== "consent") throw new Error("no proposal: " + parsed.kind);
  return parsed.proposal;
}

test("the proposal keeps the decision and the recipient the captain was shown", () => {
  expect(proposed(inbox())).toEqual({
    kind: "direct",
    id: "req",
    actorId: "nav",
    recipientId: "eng",
    text: "Go tonight?",
    intent: { kind: "decision" },
    route: "manager",
  });
});

test("the supervisor changed before the confirmation: neither the old one nor the new one gets it", () => {
  const route = inbox();
  const consent = proposed(route);
  const moved = crew((m) => (m.id === "nav" ? { ...m, managerId: "deck" } : m));
  const plan = planConsent(consent, moved, [], route.consent);
  expect(plan).toEqual({ kind: "unavailable", reason: "route_changed" });
  expect(route.asked).toEqual([{ kind: "decision" }, { kind: "decision" }]);
  expect(refusalText(plan, consentWords.ru, "x")).toBe("Не отправлено, руководитель сменился.");
  expect(refusalText(plan, consentWords.en, "x")).toBe("Not sent, the supervisor changed.");
  expect(refusalText(plan, consentWords["pt-BR"], "x")).toBe("Não enviado, o supervisor mudou.");
});

test("the supervisor was excluded: the first officer does not get it without a new confirmation", () => {
  const route = inbox();
  const plan = planConsent(proposed(route), crew((m) => (m.id === "eng" ? { ...m, excluded: out } : m)), [], route.consent);
  expect(plan).toEqual({ kind: "unavailable", reason: "route_changed" });
});

test("the sender was excluded or is gone: refused", () => {
  const route = inbox();
  const consent = proposed(route);
  expect(planConsent(consent, crew((m) => (m.id === "nav" ? { ...m, excluded: out } : m)), [], route.consent)).toEqual({ kind: "unavailable", reason: "sender_gone" });
  expect(planConsent({ ...consent, actorId: "ghost" }, crew(), [], route.consent)).toEqual({ kind: "unavailable", reason: "sender_gone" });
});

test("the recipient was excluded: refused, for a clarification as before and for a decision", () => {
  const route = inbox();
  const gone = crew((m) => (m.id === "eng" ? { ...m, excluded: out } : m));
  const clarification: PendingConsent = { kind: "direct", id: "d", actorId: "nav", recipientId: "eng", text: "t" };
  expect(planConsent(clarification, gone, [], route.consent)).toEqual({ kind: "unavailable" });
  expect(planConsent(proposed(route), gone, [], route.consent)).toEqual({ kind: "unavailable", reason: "route_changed" });
  // Excluded, yet still the route's answer: the decision does not reach them either.
  const stale = { ...route.consent, resolveRecipient: (d: Directory) => ({ ok: true, mode: "manager", recipient: d.members.find((m) => m.id === "eng") ?? agent("eng") }) };
  expect(planConsent(proposed(route), gone, [], stale)).toEqual({ kind: "unavailable", reason: "recipient_gone" });
});

test("a clarification is confirmed as before, with or without its stored intent", () => {
  const route = inbox();
  const old: PendingConsent = { kind: "direct", id: "d", actorId: "nav", recipientId: "mira", text: "t" };
  expect(planConsent(old, crew(), [], route.consent)).toEqual({ kind: "direct", recipientId: "mira" });
  expect(planConsent({ ...old, intent: { kind: "clarification", to: "mira" } }, crew(), [], route.consent)).toEqual({ kind: "direct", recipientId: "mira" });
  expect(planConsent(proposed(route), crew(), [], route.consent)).toEqual({ kind: "direct", recipientId: "eng" });
  expect(route.asked).toEqual([{ kind: "clarification", to: "mira" }, { kind: "clarification", to: "mira" }, { kind: "decision" }, { kind: "decision" }]);
});

test("a stored proposal that is not whole is refused as invalid, without an exception and without asking the route", () => {
  const route = inbox();
  const base: PendingConsent = { kind: "direct", id: "d", actorId: "nav", recipientId: "eng", text: "t" };
  const broken: PendingConsent[] = [
    { ...base, recipientId: "" },
    { ...base, intent: null },
    { ...base, intent: { to: "eng" } },
    { ...base, intent: { kind: "decision", to: "mira" } },
    { ...base, intent: { kind: "clarification" } },
    { ...base, intent: { kind: "clarification", to: "mira" } },
    { ...base, intent: { kind: "vote" } },
    { ...base, intent: "decision" },
  ];
  for (const consent of broken) expect(planConsent(consent, crew(), [], route.consent)).toEqual({ kind: "unavailable", reason: "invalid" });
  expect(route.asked).toEqual([]);
  expect(refusalText({ kind: "unavailable", reason: "invalid" }, consentWords.ru, "x")).not.toBe("x");
  expect(refusalText({ kind: "unavailable" }, consentWords.ru, "fallback")).toBe("fallback");
});
