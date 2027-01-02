import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { candidate, female } from "../ui/web/avatars";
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

/** A team hired one by one, the way the officer's seat and the form draw a newcomer. */
function teamOf(size: number, person = "Ada", ready: string[] = []) {
  const members: Member[] = [{ id: "captain", kind: "human", name: person, role: "Captain" }];
  ready.forEach((name, i) => members.push({ id: "r" + i, kind: "agent", name, role: "Tester" }));
  const team = { members, machines: [], subscriptions: [] } as Directory;
  for (let i = 0; i < size; i++) members.push({ id: "a" + i, kind: "agent", role: "Tester", ...candidate(team) });
  return members.slice(1 + ready.length);
}
const ivans = (team: Member[]) => team.flatMap((m, at) => (m.name.startsWith("Ivan") ? [at] : []));

test("Ivan is one of the first five in any place, a man, and only once", () => {
  const places = [0, 0, 0, 0, 0];
  for (let i = 0; i < 1000; i++) {
    const team = teamOf(8);
    const [at, ...more] = ivans(team);
    expect(more).toEqual([]);
    expect(team[at!]!.name).toBe("Ivan");
    expect(female(team[at!]!.avatar!)).toBe(false);
    places[at!]!++;
  }
  expect(Math.min(...places)).toBeGreaterThan(100);
});

test("no Ivan comes to a team of five, to one that has him or beside a person of that name", () => {
  for (let i = 0; i < 100; i++) {
    expect(ivans(teamOf(5, "Ada", ["Mo", "Bo", "Jo", "Al", "Di"]))).toEqual([]);
    expect(ivans(teamOf(5, "Ada", ["Ivan"]))).toEqual([]);
    expect(ivans(teamOf(5, "Ivan"))).toEqual([]);
  }
});
