import type { Connection, Directory } from "@contract";
import { takeOff } from "./RemoveSubscription";
import { withoutSubscriptions } from "./directory";
import { isMachine } from "./people";

/** F101: what goes with a person: their computers, their subscriptions and whatever stands on those computers. */
export function leaving(data: Directory, person: string) {
  const computers = data.machines.filter((m) => isMachine(m.id) && m.ownerId === person).map((m) => m.id);
  const subscriptions = data.subscriptions.filter((s) => s.ownerId === person || computers.includes(s.machineId ?? ""));
  return { computers, subscriptions };
}

/** The record without them: the agents that were there stay, with no subscription and no computer. */
export function withoutPerson(data: Directory, person: string): Directory {
  const { computers, subscriptions } = leaving(data, person);
  const next = withoutSubscriptions(data, subscriptions.map((s) => s.id));
  return {
    ...next,
    machines: next.machines.filter((m) => !computers.includes(m.id)),
    members: next.members.map((m) => (computers.includes(m.machineId ?? "") ? { ...m, machineId: undefined } : m)),
  };
}

export type PersonPorts = {
  /** F100: takes a sign-in off its computer. */
  signOut: (account: Connection) => Promise<unknown>;
  disconnect: (computer: string) => Promise<unknown>;
  save: (next: Directory) => Promise<unknown>;
  /** The account itself, and with it the person's way in. */
  remove: (person: string) => Promise<unknown>;
};

/**
 * One step after another, each good to repeat: pressing again finishes what was broken off. The account goes
 * first: a page closed in the middle leaves nobody inside.
 */
export async function removePerson(data: Directory, person: string, ports: PersonPorts, notSaved: string) {
  const { computers, subscriptions } = leaving(data, person);
  await ports.remove(person);
  for (const sub of subscriptions) {
    const { failure } = await takeOff(data, [sub] as Connection[], ports.signOut);
    // A computer that goes clears itself at its next contact; anywhere else the sign-in comes off now.
    if (failure && !computers.includes(sub.machineId ?? "")) throw failure;
  }
  for (const computer of computers) await ports.disconnect(computer);
  if ((await ports.save(withoutPerson(data, person))) === false) throw new Error(notSaved);
}
