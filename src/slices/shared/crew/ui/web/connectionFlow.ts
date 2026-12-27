import type { Connection, Directory, CrewPanelProps, Machine, Member } from "@contract";
import { isMachine } from "./people";
import { randomId } from "#api";
import { providerId, PROVIDER_NAMES, hasName, displayName } from "./catalog";

type LinkMode = Pick<CrewPanelProps, "onLive" | "canLink">;
export type ConnectionProps = LinkMode & {
  targetMemberId?: string;
  data: Directory;
  locked: boolean;
  cancel: () => void;
  /** Who connects; none: the captain. */
  viewer?: string;
};
/** `group` and `ownerId` come with a subscription that is already there, for one more of its computers. */
type Draft = Pick<Connection, "provider" | "name" | "group"> & { ownerId?: string };
export type ErrorKey =
  | "missingName"
  | "duplicateName"
  | "noOwner"
  | "noInstallation"
  | "linkUnavailable"
  | "noProvider"
  | "missingAgent"
  | "error";

export const canStart = ({ onLive, canLink }: LinkMode) => !!onLive && canLink !== false;
export function linkIssue(props: LinkMode) {
  if (props.canLink === false) return "linkUnavailable";
  if (!props.onLive) return "noProvider";
}
export function captain(data: Directory) {
  const people = data.members.filter((m) => m.kind === "human");
  return people.find((m) => m.id === "captain") ?? (people.length === 1 ? people[0] : undefined);
}
export function ownerFor(data: Directory, machine: Machine) {
  return machine.ownerId
    ? data.members.find((m) => m.kind === "human" && m.id === machine.ownerId)
    : captain(data);
}
/** Who reads the panel; none said: the captain. */
export const readerOf = (data: Directory, viewer?: string) => viewer ?? captain(data)?.id;
/** May `viewer` change what is `ownerId`'s? The captain changes everything, anybody else only their own. */
export const mayChange = (data: Directory, viewer: string | undefined, ownerId?: string) => {
  return readerOf(data, viewer) === captain(data)?.id || isOwn(data, viewer, ownerId);
};
/** A sign-in is its person's alone to make again, the captain too (the server refuses anybody else). */
export const isOwn = (data: Directory, viewer: string | undefined, ownerId?: string) =>
  (ownerId ?? captain(data)?.id) === readerOf(data, viewer);
/** A subscription stands only on the computers of its own person (the server's rule, crew/logic/document.rs). */
export function standsOn(data: Directory, owner: string | undefined, computer: string) {
  const machine = data.machines.find((m) => m.id === computer);
  return !!machine && ownerFor(data, machine)?.id === owner;
}
export function localInstallation(data: Directory) {
  const owner = captain(data);
  return (
    data.machines.find((m) => m.id === "local") ??
    data.machines.find((m) => m.id === owner?.machineId) ??
    data.machines.find((m) => !m.ownerId || m.ownerId === owner?.id)
  );
}
export function onlineInstallations(data: Directory) {
  return data.machines.filter(
    (m) =>
      m.online &&
      m.id.trim() &&
      ownerFor(data, m) &&
      data.machines.filter((v) => v.id === m.id).length === 1,
  );
}
export function availableConnections(data: Directory) {
  return data.subscriptions.filter(
    (c) =>
      c.enabled &&
      c.profileId?.trim() &&
      providerId(c.provider) &&
      data.members.some((m) => m.id === c.ownerId && m.kind === "human") &&
      data.machines.some((m) => m.id === c.machineId && m.online),
  );
}

export function operational(
  data: Directory,
  member?: Member,
  confirmed: readonly Connection[] = availableConnections(data),
) {
  return (
    member?.kind === "agent" &&
    !!member.subscriptionId &&
    confirmed.some((c) => c.id === member.subscriptionId && (
      !member.machineId || member.machineId === c.machineId ||
      (c.machineId === "local" && isMachine(member.machineId))
    ))
  );
}

/** Why an agent with a subscription cannot run, when the crew itself says: the subscription is gone or turned off, or
 * its computer is offline. Nothing for an agent with no subscription, or one stopped for another reason. */
export function unavailable(data: Directory, member?: Member) {
  if (member?.kind !== "agent" || !member.subscriptionId) return;
  const account = data.subscriptions.find((c) => c.id === member.subscriptionId);
  if (!account) return { reason: "subscriptionGone" as const, name: "" };
  if (!account.enabled) return { reason: "subscriptionOff" as const, name: displayName(account) };
  const machine = data.machines.find((m) => m.id === account.machineId);
  if (machine && !machine.online) return { reason: "machineOffline" as const, name: machine.name };
}

// Only the host can confirm a provider profile. A draft is never stored or assigned.
export function submit(
  props: ConnectionProps,
  record: Draft,
  installationId?: string,
): ErrorKey | undefined {
  if (props.locked) return;
  const { data, onLive, targetMemberId } = props;
  const name = record.name.trim();
  if (!name || name.length > 60 || /\p{Cc}/u.test(name)) return "missingName";
  // F100: the same subscription on one more computer keeps its name.
  if (!record.group && hasName(data, name)) return "duplicateName";
  const issue = linkIssue(props);
  if (issue || !onLive) return issue ?? "noProvider";
  const id = providerId(record.provider);
  if (!id || PROVIDER_NAMES[id] !== record.provider) return "noProvider";
  if (targetMemberId && !data.members.some((m) => m.kind === "agent" && m.id === targetMemberId))
    return "missingAgent";
  const current =
    installationId === undefined
      ? localInstallation(data)
      : data.machines.find((m) => m.id === installationId);
  if (
    !current?.online ||
    !current.id.trim() ||
    data.machines.filter((m) => m.id === current.id).length !== 1
  )
    return "noInstallation";
  const owner = ownerFor(data, current);
  if (!owner) return "noOwner";
  const provider = PROVIDER_NAMES[id];
  const pending: Connection = {
    name,
    id: randomId(),
    provider,
    ownerId: (record.group && record.ownerId) || owner.id,
    machineId: current.id,
    enabled: true,
    ...(record.group && { group: record.group }),
  };
  try {
    onLive(id, data, pending, targetMemberId);
  } catch {
    return "error";
  }
}
