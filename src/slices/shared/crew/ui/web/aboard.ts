import { machineName } from "./people";
import type { Directory, Machine, Member } from "@contract";
import { activeAccount } from "./staffing";

/** The flagship officer's member id: the crew's first officer is addressed by it. */
export const OFFICER_ID = "mira";

/**
 * The crew as this device can reach it: the local machine, plus the remote machines listed now (or, before the list
 * arrives, the stored ones, shown offline). Subscriptions on machines that are not listed are dropped, and the members
 * bound to them lose the binding.
 */
export function reachable(localized: Directory, remotes: readonly Machine[] | undefined): Directory {
  const local = localized.machines.filter((m) => m.id === "local");
  const listed =
    remotes ?? localized.machines.filter((m) => m.id !== "local").map((m) => ({ ...m, online: false }));
  const machines = local.concat(listed.map((m) => ({
    ...m,
    name: machineName(localized.machines, m.id, m.name),
    ownerId: m.ownerId ?? "captain",
  })));
  const subscriptions = localized.subscriptions.filter((s) => machines.some((m) => m.id === s.machineId));
  const peopleOnBoard = localized.members.map((m) =>
    m.subscriptionId && !subscriptions.some((s) => s.id === m.subscriptionId)
      ? { ...m, subscriptionId: undefined, machineId: undefined }
      : m,
  );
  return { ...localized, members: peopleOnBoard, machines, subscriptions };
}

/**
 * Puts back into a crew about to be written what `reachable` hid only for display: the subscription of a machine that is
 * not listed, that machine's row, and the binding of its members with their model and effort. A subscription gone from
 * `next` while its machine is there was removed by a person and stays removed. With nothing hidden, answers `next`.
 */
export function keepHidden(stored: Directory | undefined, next: Directory): Directory {
  const hidden = (stored?.subscriptions ?? []).filter(
    (s) => !next.machines.some((m) => m.id === s.machineId) && !next.subscriptions.some((n) => n.id === s.id),
  );
  if (!stored || !hidden.length) return next;
  const members = next.members.map((member) => {
    const was = stored.members.find((m) => m.id === member.id);
    if (member.subscriptionId || !was || !hidden.some((s) => s.id === was.subscriptionId)) return member;
    return {
      ...member,
      subscriptionId: was.subscriptionId,
      machineId: was.machineId,
      model: member.model ?? was.model,
      effort: member.effort ?? was.effort,
    };
  });
  const rows = stored.machines.filter((m) => hidden.some((s) => s.machineId === m.id));
  return {
    ...next,
    members,
    subscriptions: [...next.subscriptions, ...hidden],
    machines: [...next.machines, ...rows],
  };
}

/** The agent a terminal opens on first: the first agent of the crew, else the first officer. */
export function firstAgentId(directory: Directory): string {
  return directory.members.find((m) => m.kind === "agent" && !m.excluded)?.id ?? OFFICER_ID;
}

/** The first officer as the server answered it, if the crew has one. A crew the server has not stored yet is
 * the default one, whose officer is `OFFICER_ID`. */
export function officerOf(directory: Directory): Member | undefined {
  const id = directory.firstOfficer === undefined ? OFFICER_ID : directory.firstOfficer;
  return directory.members.find((m) => m.id === id && m.kind === "agent");
}

/** The ids stored as dismissed (gone through the airlock): only strings are kept. */
export function dismissedIds(stored: unknown): readonly string[] {
  return Array.isArray(stored) ? stored.filter((x): x is string => typeof x === "string") : [];
}

/** Who is no longer aboard: dismissed here, or excluded on the server (every device). */
export function goneIds(directory: Directory, dismissed: readonly string[]): readonly string[] {
  return [...dismissed, ...directory.members.filter((m) => m.excluded && !dismissed.includes(m.id)).map((m) => m.id)];
}

/** The 3D crew has no actors for human accounts, including the captain. */
export function rosterOf(directory: Directory, gone: readonly string[]): Set<string> {
  return new Set(directory.members.filter((m) => m.kind === "agent" && !m.excluded && !gone.includes(m.id)).map((m) => m.id));
}

/** The captain among the members, if listed. */
export function captainOf(directory: Directory): Member | undefined {
  return directory.members.find((m) => m.id === "captain");
}

/** The local machine of the crew, if listed. */
export function localMachine(directory: Directory) {
  return directory.machines.find((m) => m.id === "local");
}

/** Member names by id. */
export function namesById(directory: Directory): Record<string, string> {
  return Object.fromEntries(directory.members.map((m) => [m.id, m.name]));
}

/** The agent when it exists and has a connected account; undefined otherwise. */
export function connectedAgent(directory: Directory, id: string): Member | undefined {
  const actor = directory.members.find((m) => m.id === id && m.kind === "agent");
  return actor && activeAccount(directory, actor) ? actor : undefined;
}

/** Whether the member is still on the same account (same subscription, profile and machine) as before. */
export function onAccount(
  directory: Directory,
  memberId: string,
  account: { id: string; profileId?: string; machineId?: string },
): boolean {
  const assigned = activeAccount(directory, directory.members.find((m) => m.id === memberId));
  return !!assigned && assigned.id === account.id && assigned.profileId === account.profileId && assigned.machineId === account.machineId;
}

/** The crew with the captain's name changed. */
export function renameCaptain(directory: Directory, name: string): Directory {
  return { ...directory, members: directory.members.map((m) => (m.id === "captain" ? { ...m, name } : m)) };
}

/** Whether this member is an agent with a connected account (its tools and mailbox are available). */
export function isConnectedMember(directory: Directory, member: Member): boolean {
  return member.kind === "agent" && !!activeAccount(directory, member);
}

/** The crew shown first: the project's when hosted, the gallery's cast on the art pages, else what this browser saved. */
export function startingCrew(
  hosted: boolean,
  artOnly: boolean,
  from: { project: () => Directory; gallery: () => Directory; saved: () => Directory },
): Directory {
  if (hosted) return from.project();
  return artOnly ? from.gallery() : from.saved();
}

/** The card id of the Devices tab's phones: they have an address as a computer's card has. */
export const PHONES = "phones";
