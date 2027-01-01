import type { Directory, Member } from "@contract";
import { OFFICER_ID } from "./aboard";
import { randomId } from "#api";

const tag = (s: string) => s.normalize("NFKC").trim().toLowerCase();

/** Whether an agent, or one still being hired, has this name; `id` is the one who asks. */
export const nameTaken = (team: Directory, name: string, id?: string) =>
  [...team.members, ...(team.hiring ?? []).map((hire) => hire.person)].some((m) => m.id !== id && tag(m.name) === tag(name));

export function stageHire(team: Directory, person: Member, id: string = randomId()): Directory {
  const sub = team.subscriptions.find(s => s.id === person.subscriptionId);
  const pending = team.hiring ?? [];
  if (person.kind !== "agent" || person.id === OFFICER_ID || person.excluded || !sub?.profileId ||
      pending.some(q => q.person.id === person.id) || nameTaken(team, person.name, person.id)) return team;
  return { ...team, hiring: [...pending, { id, person, profileId: sub.profileId }] };
}

/** The captain takes away a hire that failed. */
export function dropHire(team: Directory, id: string): Directory {
  return { ...team, hiring: (team.hiring ?? []).filter((hire) => hire.id !== id) };
}

/** Stage only new hires. Neither a transfer nor an ordinary card edit starts a paid turn. */
export function queueNewMembers(before: Directory, next: Directory) {
  const added = next.members.filter(m => m.kind === "agent" && m.id !== OFFICER_ID &&
    !!m.subscriptionId && !before.members.some(old => old.id === m.id));
  if (!added.length) return next;
  let team = { ...next, members: next.members.filter(m => !added.includes(m)) };
  for (const hire of added) team = stageHire(team, hire);
  return team;
}
