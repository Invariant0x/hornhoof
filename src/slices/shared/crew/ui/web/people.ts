import type { Directory, Member, Session } from "@contract";
import { providerId } from "./catalog";

export const isMachine = (id: string | undefined): id is string => !!id && /^[0-9a-f]{64}$/.test(id);

// A machine's display name belongs to the project, even when the host reports another name.
export function machineName(machines: Directory["machines"], id: string, fallback: string) {
  return machines.find((m) => m.id === id)?.name.trim() || fallback;
}

// The membership account owns a human's name. Older sample directories
// included a translated placeholder, which must never override that account.
export function mergePeople(team: Directory, session?: Session): Directory {
  if (!session?.user) return team;
  const local = {
    id: "local",
    name: machineName(team.machines, "local", session.machineName || session.instance || "Keel"),
    platform: "Docker",
    online: true,
    ownerId: "captain",
  };
  const machines = [local, ...team.machines.filter((m) => isMachine(m.id))];
  // F101: a person whose account is gone stays while anything is theirs, so that the removal can be pressed again.
  const left = team.members.filter(
    (m) =>
      m.kind === "human" &&
      !m.excluded &&
      !session.members.some((user) => user.id === m.id) &&
      (machines.some((c) => isMachine(c.id) && c.ownerId === m.id) || team.subscriptions.some((s) => s.ownerId === m.id)),
  );
  const subscriptions = team.subscriptions.filter(
    (s) =>
      s.profileId &&
      s.machineId &&
      machines.some((m) => m.id === s.machineId) &&
      [...session.members, ...left].some((m) => m.id === s.ownerId) &&
      !!providerId(s.provider),
  );
  const members = [
    ...session.members.map((user) => {
      // The server's mark of a removed person is the truth: a person let back in loses an old one.
      const { excluded: _stale, ...previous }: Partial<Member> = team.members.find((m) => m.id === user.id && m.kind === "human") ?? {};
      return {
        ...previous,
        id: user.id,
        kind: "human" as const,
        name: user.name,
        role: previous.role || (user.owner ? "Captain" : "Member"),
        ...(user.excluded ? { excluded: user.excluded } : {}),
      };
    }),
    ...left,
    ...team.members.filter(
      (m) =>
        m.kind === "agent" &&
        !(
          m.subscriptionId &&
          team.subscriptions.some((c) => !c.profileId && c.id === m.subscriptionId) &&
          m.avatar === undefined &&
          !m.photo &&
          !m.prompt &&
          ["mira", "tech", "diner", "cook", "engineer", "botanist"].includes(m.id) &&
          ["Мира", "Лев", "Лина", "Ян", "Эли", "Дамир"].includes(m.name)
        ),
    ),
  ].map((member) => {
    const linked = subscriptions.find((s) => s.id === member.subscriptionId);
    const assigned = linked?.machineId === "local" && member.machineId && machines.some((m) => m.id === member.machineId);
    return {
      ...member,
      subscriptionId: linked?.id,
      machineId: assigned ? member.machineId : linked?.machineId ?? (member.id === "captain" ? local.id : undefined),
    };
  });
  return { members, machines, subscriptions, ...(team.characterDecisions === true ? {characterDecisions:true} : {}), ...(team.hiring?.length ? { hiring:team.hiring } : {}), ...(team.declinedDuties ? { declinedDuties: team.declinedDuties } : {}), ...(team.firstOfficer !== undefined ? { firstOfficer: team.firstOfficer } : {}), ...(team.locale ? { locale: team.locale } : {}) };
}

/** Whether a saved profile changes the signed-in user's name or e-mail (the e-mail compares in lower case). */
export function profileChanged(user: { name: string; email: string }, next: { name: string; email: string }): boolean {
  return next.name !== user.name || next.email.toLowerCase() !== user.email;
}
