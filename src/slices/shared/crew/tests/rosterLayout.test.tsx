import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory, Member } from "@contract";
import css from "../ui/web/roster.module.css";
import { matches } from "../ui/web/directory";
import View from "../ui/web/view";
import { Flow } from "../ui/web/Flow";

// The members' grid sits in the list column. With a card open beside it that column is narrow (452px at 1512×862)
// while the crew panel and the page are wide, so its columns follow the grid's own width. The rule and its numbers
// live in roster.module.css (`.roster[data-list="members"] .records`, auto-fill); vitest serves CSS modules without
// their text, so this test checks the binding: the members' list carries the module's classes and nothing in the
// markup (an inline style) sets its columns instead.
test("the members' list is laid out only by the roster module's own classes", () => {
  const directory: Directory = {
    members: ["Lara", "Mira"].map((name) => ({ id: name, name, role: "Analyst", kind: "agent" as const })),
    machines: [],
    subscriptions: [],
  };
  const html = renderToStaticMarkup(<View directory={directory} onChange={vi.fn()} onLive={vi.fn()} />);
  const list = /<div class="([^"]*)"([^>]*)data-list="members"([^>]*)>/.exec(html);
  expect(list?.[1]).toBe(css.roster);
  expect((list?.[2] ?? "") + (list?.[3] ?? "")).not.toContain("style=");
  const after = html.slice(list?.index);
  expect(after).toMatch(new RegExp(`<div class="${css.records}">`));
  expect(after).not.toMatch(/grid-template-columns|--member-columns/);
});

test("the computer lists and finds only the agents still on board after reloading", () => {
  const machine = { id: "local", name: "Mac", platform: "Docker", online: true };
  const active = { id: "lara", name: "Lara", role: "Officer", kind: "agent" as const, machineId: machine.id };
  const removed = { ...active, id: "diego", name: "Diego", excluded: { by: "captain", at: 42 } };
  const directory = { members: [active, removed], machines: [machine], subscriptions: [] };
  const html = renderToStaticMarkup(<View directory={directory} tab="machines" />);
  // Lara is counted in the badge; the list under the row is closed until it is pressed.
  expect(html).toContain("<b>1</b><span>agent</span>");
  expect(html).not.toContain("Diego");
  expect(matches(directory, machine, "Lara")).toBe(true);
  expect(matches(directory, machine, "Diego")).toBe(false);
});

test("pending hires appear once under their subscription, without controls, until approval", () => {
  const sofia = { id: "s", kind: "agent" as const, name: "Sofia", role: "Operations", subscriptionId: "sub" };
  const owner = { id: "owner", kind: "human" as const, name: "Ivan", role: "Captain" };
  const team: Directory = {
    members: [owner],
    machines: [],
    subscriptions: [{ id: "sub", provider: "Antigravity", name: "Orbit", ownerId: "owner", profileId: "p", enabled: true }],
  };
  const render = (directory: Directory) => renderToStaticMarkup(<View directory={directory} onChange={vi.fn()} />);
  for (const members of [[owner], [owner, sofia]]) {
    const directory = { ...team, members, hiring: [{ id: "h", person: sofia, profileId: "p" }] };
    const html = render(directory);
    const branch = html.match(/<article\b[^>]*>[\s\S]*?<\/article>/)?.[0] ?? "";
    expect(branch).toContain("Orbit");
    expect(html.match(/Sofia/g)).toHaveLength(1);
    const card = branch.match(/<div [^>]*data-pending="true"[^>]*>[\s\S]*?<\/div>/)?.[0] ?? "";
    expect(card).toContain("Sofia");
    expect(card).toContain("Operations");
    expect(card).toContain('role="status"');
    expect(card).not.toMatch(/<button|draggable="true"/);
    expect(directory.members).toBe(members);
  }
  // An answer no model could be taken from: the card says why, and nothing turns as if it were being asked.
  const unfit = render({ ...team, hiring: [{ id: "h", person: sofia, profileId: "p", unfit: true }] });
  expect(unfit).toContain("The first officer chose no model");
  expect(unfit).not.toContain("Choosing a model");
  expect(unfit).toMatch(/role="status"[^>]*data-unfit="true"/);
  // Nor is one asked for once the subscription is gone, or stands on another computer.
  const hiring = [{ id: "h", person: sofia, profileId: "p" }];
  for (const subscriptions of [[], [{ ...team.subscriptions[0]!, machineId: "tablet" }]])
    expect(render({ ...team, subscriptions, hiring })).toMatch(/<button[^>]*>[\s\S]{0,200}?Remove<\/button>/);
  // While the subscription is off or its computer is away nobody is asked, and the card says so.
  const off = render({ ...team, subscriptions: [{ ...team.subscriptions[0]!, enabled: false }], hiring });
  expect(off).toContain("Subscription “Orbit” is turned off.");
  expect(off).not.toContain("Choosing a model");
  const machines = [{ id: "pc", name: "Desk", platform: "Windows", online: false }];
  const there = { ...sofia, machineId: "pc" };
  const away = render({ ...team, machines, subscriptions: [{ ...team.subscriptions[0]!, machineId: "pc" }], hiring: [{ ...hiring[0]!, person: there }] });
  expect(away).toContain("Computer “Desk” is offline.");
  // Only such a card can be taken away.
  expect(unfit).toMatch(/<button[^>]*>[\s\S]{0,200}?Remove<\/button>/);
  const approved = render({ ...team, members: [owner, { ...sofia, model: "approved" }] });
  expect(approved).not.toContain('data-pending="true"');
  expect(approved).toContain('draggable="true"');
  expect(approved).toContain("Sofia");
});

test("a line with no agents is drawn first, so the shared way into the badge stays bright", () => {
  const person = { id: "a" } as Member;
  const html = renderToStaticMarkup(
    <Flow label="x" opened={false} toggle={() => {}} lines={[
      { id: "one", icon: null, name: "Antigravity", people: [person] },
      { id: "none", icon: null, name: "Claude", people: [] },
    ]} />,
  );
  expect([...html.matchAll(/<path data-off="(\w+)"/g)].map((found) => found[1])).toEqual(["true", "false"]);
});
