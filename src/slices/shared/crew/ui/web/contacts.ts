import type { Directory, Member, Session, WorkItem } from "@contract";
import type { Language } from "#locale";
import { avatarFor, female } from "./avatars";
import { localPhoto } from "./profile";
import { activeAccount, initialTeam, localizeTeam } from "./staffing";
import { providerMark } from "./marks";
import { mergePeople } from "./people";

/** One person on the ship as the scene shows them (the scene's own contact type has the same shape). */
export type HostContact = {
  name: string;
  role: string;
  subscription: string;
  providerMark?: string;
  online: boolean;
  kind?: "human" | "agent";
  task?: string;
  left?: boolean;
  image?: string;
  position?: string;
  avatar?: number;
  gender?: "male" | "female";
  department?: string;
  room?: string;
  status?: string;
  /** Whose agent this is; absent while one person is on the ship. */
  person?: { id: string; name: string };
};
/** Where a person is on the ship right now (the scene's own roster entry has at least these fields). */
export type HostPlacement = { id: string; room: string; action: string };

export function namedCrew(saved: Directory | undefined, session: Session, language: Language) {
  return localizeTeam(mergePeople(saved ?? initialTeam(), session), language);
}

/** The person an agent belongs to: the owner of its subscription, as the server has it. */
function ownerOf(directory: Directory, member: Member, people: readonly Member[]) {
  if (member.kind !== "agent") return undefined;
  // A reserve belongs to whoever lent it, so the agent is judged by the subscription it goes back to.
  const own = directory.subscriptions.find((s) => s.id === (member.homeSubscriptionId ?? member.subscriptionId));
  return people.find((p) => p.id === own?.ownerId);
}

export function buildHostContacts({
  directory,
  roster,
  items,
  runningTaskId,
  dismissed,
  labels,
  artOnly = false,
  fallbackPortrait,
  faces,
}: {
  directory: Directory;
  roster: readonly HostPlacement[];
  items: readonly WorkItem[];
  runningTaskId?: string;
  dismissed: readonly string[];
  labels: { off: string; away: string; board: string };
  artOnly?: boolean;
  fallbackPortrait?: { sheet: string; pictures: Readonly<Record<string, string>> };
  /** The portraits of the agents' bodies aboard, by member id. Given: the ship has bodies, and an agent whose
   * portrait is not here yet has none. */
  faces?: Readonly<Record<string, string>>;
}): {
  contacts: Record<string, HostContact>;
  bridgeContacts: Record<string, HostContact>;
} {
  const contacts: Record<string, HostContact> = {};
  const bridgeContacts: Record<string, HostContact> = {};
  const people = directory.members.filter((m) => m.kind === "human" && !m.excluded);
  for (const member of directory.members) {
    const owner = ownerOf(directory, member, people);
    const key = member.id;
    const agent = member.kind === "agent";
    const sub = member.subscriptionId
      ? directory.subscriptions.find((s) => s.id === member.subscriptionId)
      : undefined;
    const current = roster.find((r) => r.id === key);
    const task =
      items.find((item) => item.id === runningTaskId && item.ownerIds.includes(key)) ??
      items.find((item) => item.status === "active" && item.ownerIds.includes(key));
    // A whole picture of this member. Without bodies an agent without one is drawn from a sheet of portraits.
    const own = localPhoto(member.photo) ?? faces?.[key];
    const sprite = faces && agent ? undefined : avatarFor(member.avatar);
    const online = agent ? !!activeAccount(directory, member) && !dismissed.includes(key) : true;
    const fallbackPosition = artOnly ? fallbackPortrait?.pictures[key] : undefined;
    const contact: HostContact = {
      name: member.name,
      kind: member.kind,
      role: member.role,
      subscription: sub?.name ?? labels.off,
      providerMark: agent && sub ? providerMark(sub.provider) : undefined,
      online,
      ...((dismissed.includes(key) || member.excluded) && { left: true }),
      image: own ?? sprite?.image ?? (fallbackPosition ? fallbackPortrait?.sheet : undefined),
      position: own ? undefined : (sprite?.position ?? fallbackPosition),
      avatar: own ? undefined : member.avatar,
      gender: member.avatar === undefined ? undefined : female(member.avatar) ? "female" : "male",
      department: member.department,
      room: current?.room,
      status: dismissed.includes(key)
        ? labels.away
        : current
          ? [current.room, current.action].filter(Boolean).join(" · ")
          : labels.board,
      task: task?.title,
      ...(owner && people.length > 1 && { person: { id: owner.id, name: owner.name } }),
    };
    contacts[key] = contact;
    if (agent && !dismissed.includes(key)) bridgeContacts[key] = contact;
  }
  return { contacts, bridgeContacts };
}

