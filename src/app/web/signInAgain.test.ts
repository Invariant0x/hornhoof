import type { Connection } from "@contract";
import { expect, test, vi } from "vitest";
import { afterSignIn, renewedProfile, repeatSignIn, type Pending } from "./signInAgain";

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
  afterSignIn(pending, close, connect);
  expect([close.mock.calls.length, connect.mock.calls.length]).toEqual([1, 0]);
});

test("F45: a new connection gets its own profile and is written to the crew", () => {
  expect(renewedProfile(fresh)).toBeUndefined();
  const close = vi.fn(),
    connect = vi.fn();
  afterSignIn(fresh, close, connect);
  expect([close.mock.calls.length, connect.mock.calls.length]).toEqual([0, 1]);
});

test("F45: nothing opens for a viewer who may not link, an unknown provider or a subscription without a profile", () => {
  expect(repeatSignIn(account, false)).toBeUndefined();
  expect(repeatSignIn({ ...account, provider: "Unknown" }, true)).toBeUndefined();
  expect(repeatSignIn({ ...account, profileId: undefined }, true)).toBeUndefined();
});
