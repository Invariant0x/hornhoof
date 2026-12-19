import type { Connection, Directory, CrewPanelProps, Machine, Member } from "@contract";
import { providerId, PROVIDER_NAMES, uid, hasName } from "./catalog";

type LinkMode = Pick<CrewPanelProps, "onLive" | "canLink">;
export type ConnectionProps = LinkMode & {
  targetMemberId?: string;
  data: Directory;
  locked: boolean;
  cancel: () => void;
};
type Draft = Pick<Connection, "provider" | "name">;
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
function captain(data: Directory) {
  const people = data.members.filter((m) => m.kind === "human");
  return people.find((m) => m.id === "captain") ?? (people.length === 1 ? people[0] : undefined);
}
export function ownerFor(data: Directory, machine: Machine) {
  return machine.ownerId
    ? data.members.find((m) => m.kind === "human" && m.id === machine.ownerId)
    : captain(data);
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
      data.machines.some(
        (m) => m.id === c.machineId && m.online && (!m.ownerId || m.ownerId === c.ownerId),
      ),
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
    confirmed.some((c) => c.id === member.subscriptionId && (!member.machineId || member.machineId === c.machineId))
  );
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
  if (hasName(data, name)) return "duplicateName";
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
    id: uid(),
    provider,
    ownerId: owner.id,
    machineId: current.id,
    enabled: true,
  };
  try {
    onLive(id, data, pending, targetMemberId);
  } catch {
    return "error";
  }
}
