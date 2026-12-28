import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { candidate } from "../ui/web/avatars";
import { dropHire } from "../ui/web/hiring";

test("a hire that failed leaves the queue and takes its candidate with it", () => {
  const person = { id: "s", kind: "agent", name: "Sofia" } as Member;
  const other = { id: "t", kind: "agent", name: "Tom" } as Member;
  const team = { members: [other], machines: [], subscriptions: [],
    hiring: [{ id: "h", person, profileId: "p", unfit: true }, { id: "k", person: other, profileId: "p" }] } as Directory;
  expect(dropHire(team, "h").hiring?.map((hire) => hire.id)).toEqual(["k"]);
  expect(dropHire(team, "h").members).toEqual([other]);
});

test("the form offers no portrait of somebody still waiting to be hired", () => {
  const hiring = Array.from({ length: 99 }, (_, avatar) => ({ id: "h" + avatar, profileId: "p", person: { id: "p" + avatar, kind: "agent", name: "N" + avatar, role: "Tester", avatar } }));
  expect(candidate({ members: [], machines: [], subscriptions: [], hiring } as Directory).avatar).toBe(99);
});
