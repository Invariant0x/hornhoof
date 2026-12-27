import type { Connection, Directory, Member } from "@contract";
import { expect, test, vi } from "vitest";
import { confirmSubscription, queueNewMembers } from "../../slices/shared/crew/ui/web";
import { afterSignIn, endsFirstRun, newcomerOf, renewedProfile, repeatSignIn, withNewcomer, type Pending } from "./signInAgain";

const account: Connection = {
  id: "s",
  name: "Claude",
  provider: "Claude",
  ownerId: "0",
  enabled: true,
  profileId: "p",
  machineId: "local",
  cap: 40,
};
const fresh: Pending = { account: { ...account, profileId: undefined }, embedded: false };

test("F45: a repeated sign-in goes into the same profile and writes nothing to the crew", () => {
  const pending = repeatSignIn(account, true)!;
  expect(pending).toEqual({ account, again: true, embedded: false });
  expect(renewedProfile(pending)).toBe("p");
  const close = vi.fn(),
    connect = vi.fn();
  afterSignIn(pending, "p", close, connect);
  expect([close.mock.calls.length, connect.mock.calls.length]).toEqual([1, 0]);
  // The profile was gone and the sign-in made a new one: the crew's record takes it.
  afterSignIn(pending, "p2", close, connect);
  expect([close.mock.calls.length, connect.mock.calls.length]).toEqual([1, 1]);
});

test("F45: a new connection gets its own profile and is written to the crew", async () => {
  expect(renewedProfile(fresh)).toBeUndefined();
  const close = vi.fn(),
    connect = vi.fn(async () => false);
  // A crew that was not written is told to the sign-in's window, which stays usable.
  expect(await afterSignIn(fresh, "p", close, connect)).toBe(false);
  expect([close.mock.calls.length, connect.mock.calls.length]).toEqual([0, 1]);
});

test("F45: nothing opens for a viewer who may not link, an unknown provider or a subscription without a profile", () => {
  expect(repeatSignIn(account, false)).toBeUndefined();
  expect(repeatSignIn({ ...account, provider: "Unknown" }, true)).toBeUndefined();
  expect(repeatSignIn({ ...account, profileId: undefined }, true)).toBeUndefined();
});

test("an agent whose subscription is connected from the hiring form waits for the hire", () => {
  const officer = { id: "mira", kind: "agent", name: "Mira", role: "First officer", subscriptionId: "s" } as Member;
  const lev = { id: "new", kind: "agent", name: "Lev", role: "Tester" } as Member;
  const crew: Directory = {
    members: [{ id: "0", kind: "human", name: "Captain", role: "" }, officer],
    machines: [{ id: "local", name: "Home", platform: "Linux", online: true }],
    subscriptions: [account],
  };
  const second = { ...fresh.account, id: "s2", name: "Second" };
  const newcomer = newcomerOf(crew, { ...crew, members: [...crew.members, lev] }, "new");
  const pending: Pending = { ...fresh, account: second, target: "new", newcomer };
  const linked = confirmSubscription(withNewcomer(crew, pending), second, "p2", "en", "new");
  const next = queueNewMembers(crew, linked.directory);
  expect(next.hiring).toMatchObject([{ profileId: "p2", person: { id: "new", name: "Lev", subscriptionId: "s2" } }]);
  expect(next.members.map((m) => m.id)).toEqual(["0", "mira"]);
  // One who is aboard is bound as they are.
  expect(newcomerOf(crew, crew, "mira")).toBeUndefined();
});

test("an invited person's connection never ends as the first run does", () => {
  // The officer has no subscription, so this one would seat them.
  const crew: Directory = {
    members: [
      { id: "member-1", kind: "human", name: "Vasya", role: "Member" },
      { id: "mira", kind: "agent", name: "Mira", role: "First officer" },
    ],
    machines: [{ id: "tower", name: "Tower", platform: "Linux", online: true, ownerId: "member-1" }],
    subscriptions: [],
  };
  const own = { ...fresh.account, ownerId: "member-1", machineId: "tower" };
  const { bind } = confirmSubscription(crew, own, "p1", "en");
  expect(bind).toBeTruthy();
  expect(endsFirstRun(fresh, bind, false)).toBe(false);
  expect(endsFirstRun(fresh, bind, true)).toBe(true);
});
