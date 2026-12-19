import type { Directory, Session, WorkItem } from "@contract";
import type { Language } from "#locale";
import { avatarFor, female } from "./avatars";
import { localPhoto } from "./profile";
import { activeAccount, initialTeam, localizeTeam } from "./staffing";
import { mergePeople } from "./people";

/** One person on the ship as the scene shows them (the scene's own contact type has the same shape). */
export type HostContact = {
  name: string;
  role: string;
  subscription: string;
  online: boolean;
  kind?: "human" | "agent";
  task?: string;
  image?: string;
  position?: string;
  avatar?: number;
  gender?: "male" | "female";
  department?: string;
  room?: string;
  status?: string;
};
/** Where a person is on the ship right now (the scene's own roster entry has at least these fields). */
export type HostPlacement = { id: string; room: string; action: string };

export function namedCrew(saved: Directory | undefined, session: Session, language: Language) {
  return localizeTeam(mergePeople(saved ?? initialTeam(), session), language);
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
}: {
  directory: Directory;
  roster: readonly HostPlacement[];
  items: readonly WorkItem[];
  runningTaskId?: string;
  dismissed: readonly string[];
  labels: { off: string; away: string; board: string };
  artOnly?: boolean;
  fallbackPortrait?: { sheet: string; pictures: Readonly<Record<string, string>> };
}): {
  contacts: Record<string, HostContact>;
  bridgeContacts: Record<string, HostContact>;
  workingIds: Set<string>;
} {
  const contacts: Record<string, HostContact> = {};
  const bridgeContacts: Record<string, HostContact> = {};
  const workingIds = new Set<string>();
  for (const member of directory.members) {
    const key = member.id;
    const agent = member.kind === "agent";
    const sub = member.subscriptionId
      ? directory.subscriptions.find((s) => s.id === member.subscriptionId)
      : undefined;
    const current = roster.find((r) => r.id === key);
    const task =
      items.find((item) => item.id === runningTaskId && item.ownerIds.includes(key)) ??
      items.find((item) => item.status === "active" && item.ownerIds.includes(key));
    const photo = localPhoto(member.photo);
    const sprite = avatarFor(member.avatar);
    const online = agent ? !!activeAccount(directory, member) && !dismissed.includes(key) : true;
    if (task && online) workingIds.add(key);
    const fallbackPosition = artOnly ? fallbackPortrait?.pictures[key] : undefined;
    const contact: HostContact = {
      name: member.name,
      kind: member.kind,
      role: member.role,
      subscription: sub?.name ?? labels.off,
      online,
      image: photo ?? sprite?.image ?? (fallbackPosition ? fallbackPortrait?.sheet : undefined),
      position: photo ? undefined : (sprite?.position ?? fallbackPosition),
      avatar: member.avatar,
      gender: member.avatar === undefined ? undefined : female(member.avatar) ? "female" : "male",
      department: member.department,
      room: current?.room,
      status: dismissed.includes(key)
        ? labels.away
        : current
          ? [current.room, current.action].join(" · ")
          : labels.board,
      task: task?.title,
    };
    contacts[key] = contact;
    if (agent && !dismissed.includes(key)) bridgeContacts[key] = contact;
  }
  return { contacts, bridgeContacts, workingIds };
}

