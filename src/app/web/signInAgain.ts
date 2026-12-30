import type { Connection, Directory, Member } from "@contract";
import { providerId } from "../../slices/shared/crew/ui/web";

/** A sign-in the host has open: of a new connection, or `again` of one the crew already has. `newcomer` is the agent it
 * was opened for when the crew does not have them yet: the form they were filled in is closed by the sign-in. */
export type Pending = { account: Connection; target?: string; newcomer?: Member; embedded: boolean; again?: boolean };

/** Who the sign-in was opened for, when only the form has them. */
export const newcomerOf = (crew: Directory, form: Directory, target?: string) =>
  crew.members.some((m) => m.id === target) ? undefined : form.members.find((m) => m.id === target);

/** The crew with that agent, to be bound to the connection and hired. */
export const withNewcomer = (crew: Directory, { newcomer }: Pending): Directory =>
  newcomer ? { ...crew, members: [...crew.members, newcomer] } : crew;

// F45: the same subscription and profile; only the service's sign-in is renewed.
export function repeatSignIn(account: Connection, canLink: boolean): Pending | undefined {
  if (!canLink || !account.profileId || !providerId(account.provider)) return undefined;
  return { account, again: true, embedded: false };
}

/** The profile the sign-in goes into; a new connection gets its own. */
export const renewedProfile = (pending: Pending) => (pending.again ? pending.account.profileId : undefined);

/** Nothing in the crew changes on a repeated sign-in into the same profile: no row, no assignment, no officer to seat. */
export function afterSignIn(pending: Pending, profileId: string, close: () => void, connect: () => Promise<boolean | undefined>) {
  if (renewedProfile(pending) !== profileId) return connect();
  close();
}

/** A sign-in that seats the officer ends as the first run does, with a write of the whole project: the captain's alone. */
export const endsFirstRun = (pending: Pending, bind: unknown, canLink: boolean) => pending.embedded || (!!bind && canLink);
