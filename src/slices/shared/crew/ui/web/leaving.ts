import type { Connection, Directory } from "@contract";
import { takeOff } from "./RemoveSubscription";
import { withoutSubscriptions } from "./directory";
import { isMachine } from "./people";

/**
 * F101: what goes with a person: their computers, their subscriptions and whatever stands on those computers.
 * `known`: computers of theirs that `data` may no longer name.
 */
export function leaving(data: Directory, person: string, known: readonly string[] = []) {
  const own = data.machines.filter((m) => isMachine(m.id) && m.ownerId === person).map((m) => m.id);
  const computers = [...new Set([...known, ...own])];
  const subscriptions = data.subscriptions.filter((s) => s.ownerId === person || computers.includes(s.machineId ?? ""));
  return { computers, subscriptions };
}

/** The record without the person and what is theirs: the agents that were there stay, with no subscription and no computer. */
export function withoutPerson(data: Directory, person: string, known: readonly string[] = []): Directory {
  const { computers, subscriptions } = leaving(data, person, known);
  const next = withoutSubscriptions(data, subscriptions.map((s) => s.id));
  return {
    ...next,
    machines: next.machines.filter((m) => !computers.includes(m.id)),
    members: next.members.filter((m) => m.id !== person).map((m) => (computers.includes(m.machineId ?? "") ? { ...m, machineId: undefined } : m)),
  };
}

/**
 * The sign-ins of a computer put out are wiped with it, so their records go too. Its agents stay on it, with no
 * subscription.
 */
export function withoutSignIns(data: Directory, computer: string): Directory {
  const gone = data.subscriptions.filter((s) => s.machineId === computer).map((s) => s.id);
  const next = withoutSubscriptions(data, gone);
  const members = next.members.map((m, i) => (gone.includes(data.members[i]!.subscriptionId ?? "") ? { ...m, machineId: computer } : m));
  return { ...next, members };
}

export type PersonPorts = {
  /** F100: takes a sign-in off its computer. */
  signOut: (account: Connection) => Promise<unknown>;
  disconnect: (computer: string) => Promise<unknown>;
  /** Writes what `change` makes of the stored crew as it is by then. */
  save: (change: (stored: Directory) => Directory) => Promise<unknown>;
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
  let refused: unknown;
  for (const sub of subscriptions) {
    const { failure } = await takeOff(data, [sub] as Connection[], ports.signOut);
    // A computer that goes clears itself at its next contact; anywhere else the sign-in has to come off.
    if (failure && !computers.includes(sub.machineId ?? "")) refused ??= failure;
  }
  for (const computer of computers) await ports.disconnect(computer);
  if (refused) throw refused;
  if ((await ports.save((stored) => withoutPerson(stored, person, computers))) === false) throw new Error(notSaved);
}
