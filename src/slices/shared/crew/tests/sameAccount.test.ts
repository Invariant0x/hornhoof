import { expect, it } from "vitest";
import type { Connection, Directory } from "@contract";
import { providerSubtitle } from "../ui/web/directory";
import { confirmSubscription } from "../ui/web/staffing";

const there: Connection = {
  id: "a", name: "Work", provider: "Claude", ownerId: "0", machineId: "far", profileId: "p1", enabled: false, cap: 70,
};
const data = {
  members: [{ id: "lara", kind: "agent", name: "Lara" }],
  machines: [],
  subscriptions: [there],
} as unknown as Directory;

it("a record that joins a subscription takes what it has, and a switched off one takes nobody", () => {
  const item: Connection = { ...there, id: "b", machineId: "local", profileId: undefined, group: "a" };
  const { directory, bind } = confirmSubscription(data, item, "p2", "ru", "lara", ["mira"]);
  const [first, joined] = directory.subscriptions;
  expect(first).toEqual({ ...there, group: "a" });
  expect(joined).toMatchObject({ id: "b", name: "Work", cap: 70, enabled: false, group: "a" });
  expect(bind).toBe(false);
  expect(directory.members[0]!.subscriptionId).toBeUndefined();
});

it("the plan and the mail of the sign-in stand under the name", () => {
  expect(providerSubtitle({ ...there, signIn: { plan: "max", mail: "a@b.c" } })).toBe("Max · a@b.c");
});
