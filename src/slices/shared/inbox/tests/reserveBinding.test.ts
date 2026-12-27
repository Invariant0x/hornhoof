import type { Directory } from "@contract";
import { expect, test } from "vitest";
import shared from "../../crew/contract/reserve-binding.cases.json?raw";
import { resolveBinding } from "../ui/web/delivery";

// The same cases are read by the server's test of crew facts. The web keys a letter by the subscription and its
// profile; the model and effort of `expect` bind the server's permissions and are no part of that key.
type Case = {
  name: string;
  member: { id: string };
  subscriptions: object[];
  expect: { subscriptionId: string; profileId: string };
};
const { cases } = JSON.parse(shared) as { cases: Case[] };

test.each(cases)("F45 reserve binding: $name", ({ member, subscriptions, expect: bound }) => {
  const directory = { members: [member], subscriptions, machines: [] } as unknown as Directory;
  expect(resolveBinding(directory, member.id)).toMatchObject({
    available: true,
    binding: { subscriptionId: bound.subscriptionId, profileId: bound.profileId },
  });
});
