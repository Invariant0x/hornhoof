import type { Connection } from "@contract";
import { providerId } from "../../slices/shared/crew/ui/web";

/** A sign-in the host has open: of a new connection, or `again` of one the crew already has. */
export type Pending = { account: Connection; target?: string; embedded: boolean; again?: boolean };

// F45: the same subscription and profile; only the service's sign-in is renewed.
export function repeatSignIn(account: Connection, canLink: boolean): Pending | undefined {
  if (!canLink || !account.profileId || !providerId(account.provider)) return undefined;
  return { account, again: true, embedded: false };
}

/** The profile the sign-in goes into; a new connection gets its own. */
export const renewedProfile = (pending: Pending) => (pending.again ? pending.account.profileId : undefined);

/** Nothing in the crew changes on a repeated sign-in: no row, no assignment, no officer to seat. */
export function afterSignIn(pending: Pending, close: () => void, connect: () => void) {
  if (pending.again) close();
  else connect();
}
