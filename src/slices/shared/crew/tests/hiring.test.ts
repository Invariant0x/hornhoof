import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { dropHire } from "../ui/web/hiring";

test("a hire that failed leaves the queue and takes its candidate with it", () => {
  const person = { id: "s", kind: "agent", name: "Sofia" } as Member;
  const other = { id: "t", kind: "agent", name: "Tom" } as Member;
  const team = { members: [other], machines: [], subscriptions: [],
    hiring: [{ id: "h", person, profileId: "p", unfit: true }, { id: "k", person: other, profileId: "p" }] } as Directory;
  expect(dropHire(team, "h").hiring?.map((hire) => hire.id)).toEqual(["k"]);
  expect(dropHire(team, "h").members).toEqual([other]);
});
