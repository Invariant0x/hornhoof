import type { Directory, Session } from "@contract";
import { providerId } from "./catalog";

// The membership account owns a human's name. Older sample directories
// included a translated placeholder, which must never override that account.
export function mergePeople(team: Directory, session?: Session): Directory {
  if (!session?.user) return team;
  const local = {
    id: "local",
    name: session.machineName || session.instance || "Keel",
    platform: "Docker",
    online: true,
    ownerId: "captain",
  };
  const machines = [local, ...team.machines.filter((m) => m.id !== "local" && /^[a-f0-9]{64}$/.test(m.id))];
  const subscriptions = team.subscriptions.filter(
    (s) =>
      s.profileId &&
      s.machineId &&
      machines.some((m) => m.id === s.machineId) &&
      session.members.some((m) => m.id === s.ownerId) &&
      !!providerId(s.provider),
  );
  const members = [
    ...session.members.map((user) => {
      const previous = team.members.find((m) => m.id === user.id && m.kind === "human");
      return {
        ...previous,
        id: user.id,
        kind: "human" as const,
        name: user.name,
        role: previous?.role || (user.owner ? "Captain" : "Member"),
      };
    }),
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
    return {
      ...member,
      subscriptionId: linked?.id,
      machineId: linked?.machineId ?? (member.id === "captain" ? local.id : undefined),
    };
  });
  return { members, machines, subscriptions };
}

/** Whether a saved profile changes the signed-in user's name or e-mail (the e-mail compares in lower case). */
export function profileChanged(user: { name: string; email: string }, next: { name: string; email: string }): boolean {
  return next.name !== user.name || next.email.toLowerCase() !== user.email;
}
