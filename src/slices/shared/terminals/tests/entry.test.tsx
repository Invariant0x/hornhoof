import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { copy } from "../ui/web/copy";
import { createLiveChannel } from "../ui/web/live";
import { resolve, shownFirst, type Assignment } from "../ui/web/session";
import View, { phaseText } from "../ui/web/view";

const directory: Directory = {
  members: [
    { id: "a", kind: "agent", name: "Alice", role: "Analyst", model: "gpt-5", subscriptionId: "s" },
    { id: "h", kind: "human", name: "Kira", role: "Coordinator" },
  ],
  subscriptions: [
    { id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "confirmed" },
  ],
  machines: [{ id: "x", name: "x", online: true, platform: "macOS" }],
};
const languages = ["en", "ru", "pt-BR"] as const;

test("entering from the chat or from the profile card is one session: same request, same channel identity", () => {
  const bodies: Record<string, unknown>[] = [];
  const request = vi.fn(async (_: Assignment, body: Record<string, unknown>) => {
    bodies.push(body);
    return new Promise(() => {});
  });
  const factory = createLiveChannel(request);
  const entries = ["chat", "profile"].map(() => {
    const route = resolve(directory, "a");
    if ("reason" in route) throw Error(route.reason);
    // The host builds the assignment from the route alone, whichever view opened the terminal.
    const assignment: Assignment = {
      memberId: route.member.id,
      subscriptionId: route.subscription.id,
      ownerId: route.owner.id,
      machineId: route.machine.id,
      provider: route.subscription.provider,
      profileId: route.subscription.profileId,
      model: route.member.model,
      effort: route.member.effort,
    };
    const channel = factory(assignment);
    const view = channel.attach({ cols: 80, rows: 24 }, () => {});
    return { channel, view, key: route.key };
  });
  entries.forEach((e) => e.view.dispose());
  expect(entries[0]!.key).toBe(entries[1]!.key);
  expect(entries[0]!.channel.assignment).toEqual(entries[1]!.channel.assignment);
  const attaches = bodies.filter((b) => b.action === "attach");
  expect(attaches).toHaveLength(2);
  expect(attaches[0]).toEqual(attaches[1]);
  expect(attaches[0]).toMatchObject({ expectedProfile: "confirmed", agentId: "a" });
});

test("back says where it leads: the chat by default, the profile card when that is where it came from", () => {
  for (const language of languages) {
    const words = copy[language];
    const show = (returnTo?: "chat" | "profile") =>
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <View directory={directory} memberId="a" returnTo={returnTo} onBack={vi.fn()} />
        </LocaleProvider>,
      );
    expect(show()).toContain(words.back);
    expect(show("chat")).toContain(words.back);
    expect(show("profile")).toContain(words.backProfile);
    expect(show("profile")).not.toContain(`>${words.back}<`);
    expect(words.backProfile).not.toBe(words.back);
  }
});

test("a changed subscription or profile is a different session and the terminal says so in every language", () => {
  const before = resolve(directory, "a");
  const moved = structuredClone(directory);
  moved.subscriptions[0]!.profileId = "other";
  const after = resolve(moved, "a");
  if ("reason" in before || "reason" in after) throw Error("unexpected");
  expect(after.key).not.toBe(before.key);
  for (const language of languages) expect(copy[language].changed.length).toBeGreaterThan(20);
  expect(copy.ru.changed).toMatch(/[А-Яа-яЁё]/);
  expect(copy["pt-BR"].changed).not.toBe(copy.en.changed);
});

test("another member opened on the same page is not told as a change, a change of the same member is", () => {
  const two = structuredClone(directory);
  two.members.push({ ...structuredClone(two.members[0]!), id: "c" });
  const of = (d: Directory, id: string) => {
    const route = resolve(d, id);
    if ("reason" in route) throw Error(route.reason);
    return route;
  };
  const alice = of(two, "a");
  const other = of(two, "c");
  expect(shownFirst(undefined, alice)).toBe(alice);
  expect(shownFirst(alice, other)).toBe(other);
  const moved = structuredClone(two);
  moved.subscriptions[0]!.profileId = "other";
  expect(shownFirst(alice, of(moved, "a")).key).toBe(alice.key);
});

test("a changed model, effort or machine of the member is a different session, a changed name is not", () => {
  const keyOf = (change: (d: Directory) => void) => {
    const moved = structuredClone(directory);
    change(moved);
    const route = resolve(moved, "a");
    if ("reason" in route) throw Error(route.reason);
    return route.key;
  };
  const before = keyOf(() => {});
  expect(keyOf((d) => (d.members[0]!.model = "gpt-5-mini"))).not.toBe(before);
  expect(keyOf((d) => (d.members[0]!.effort = "high"))).not.toBe(before);
  expect(
    keyOf((d) => {
      d.machines.push({ id: "y", name: "y", online: true, platform: "Linux" });
      d.subscriptions[0]!.machineId = "y";
    }),
  ).not.toBe(before);
  // The person stays the same session: renaming or changing the role does not end it.
  expect(keyOf((d) => (d.members[0]!.name = "Alice B."))).toBe(before);
  expect(keyOf((d) => (d.members[0]!.role = "Lead"))).toBe(before);
});

test("entry states are honest in every language: no connection, denied, stopped, revoked, paused", () => {
  for (const language of languages) {
    const words = copy[language];
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View directory={directory} memberId="a" />
      </LocaleProvider>,
    );
    expect(html).toContain(words.noService);
    // F66's states: a refusal is "denied", an end is "stopped" (or "revoked" for an excluded member).
    expect(phaseText("denied", words)).toBe(words.deniedText);
    expect(phaseText("stopped", words)).toBe(words.stoppedText);
    expect(phaseText("revoked", words)).toBe(words.revokedText);
    expect(phaseText("paused", words)).toBe(words.pausedText);
  }
});
