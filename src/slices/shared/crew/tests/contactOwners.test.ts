import { expect, test } from "vitest";
import type { Directory } from "@contract";
import { buildHostContacts } from "../ui/web/contacts";

const directory = (members: object[], subscriptions: object[] = []) =>
  ({ members, subscriptions, machines: [] }) as unknown as Directory;
const person = (id: string, name: string) => ({ id, name, kind: "human", role: "Member" });
const agent = (id: string, over: object) => ({ id, name: id, kind: "agent", role: "Engineer", ...over });
const owners = (d: Directory) =>
  Object.fromEntries(
    Object.entries(
      buildHostContacts({ directory: d, roster: [], items: [], dismissed: [], labels: { off: "", away: "", board: "" } }).bridgeContacts,
    ).map(([id, c]) => [id, c.person?.name]),
  );

const subscriptions = [{ id: "s1", ownerId: "u1" }, { id: "s2", ownerId: "u2" }];

test("the person up the managers, else the owner of the agent's own subscription", () => {
  const members = [
    person("u1", "Ivan"),
    person("u2", "Liza"),
    agent("boss", { managerId: "u2", subscriptionId: "s1" }),
    agent("under", { managerId: "boss" }),
    agent("own", { subscriptionId: "s1" }),
    // On a reserve of somebody else the agent stays with its person.
    agent("moved", { subscriptionId: "s2", homeSubscriptionId: "s1" }),
    agent("nobody", { managerId: "nobody" }),
  ];
  expect(owners(directory(members, subscriptions))).toEqual({
    boss: "Liza", under: "Liza", own: "Ivan", moved: "Ivan", nobody: undefined,
  });
});

test("one person on the ship needs no grouping", () => {
  const members = [person("u1", "Ivan"), agent("own", { managerId: "u1" })];
  expect(owners(directory(members))).toEqual({ own: undefined });
});
