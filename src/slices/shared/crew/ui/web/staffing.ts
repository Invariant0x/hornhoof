import type { Connection, Directory, Member } from "@contract";
import type { Language } from "#locale";
import { OFFICER_ID, officerOf } from "./aboard";
import { candidate } from "./avatars";
import { bindMember, put } from "./directory";
import { migrateProfiles } from "./migrate";
import { skillIds } from "./skills";

const castIds = [OFFICER_ID, "tech", "diner", "cook", "botanist", "engineer"];
// The names and roles of the cast, in the order of `castIds`; the first is the first officer's.
const standard = {
  en: [
    ["Mira", "Team coordinator"],
    ["Leo", "Risk analyst"],
    ["Lina", "Market analyst"],
    ["Jan", "iOS developer"],
    ["Ellie", "Researcher"],
    ["Damir", "Android developer"],
  ],
  "pt-BR": [
    ["Mira", "Coordenadora da equipe"],
    ["Leo", "Analista de risco"],
    ["Lina", "Analista de mercado"],
    ["Jan", "Desenvolvedor iOS"],
    ["Ellie", "Pesquisadora"],
    ["Damir", "Desenvolvedor Android"],
  ],
  ru: [
    ["Мира", "Координатор команды"],
    ["Лев", "Специалист по рискам"],
    ["Лина", "Аналитик рынка"],
    ["Ян", "Разработчик iOS"],
    ["Эли", "Исследователь"],
    ["Дамир", "Разработчик Android"],
  ],
};
const officerSkills = () => [
  "mission-dialogue",
  "mission-scope",
  "mission-research",
  "mission-team",
  "mission-display",
  "mission-steward",
  "ops-schedule",
  "ops-meeting",
];
/** A first officer hired with no word about skills has those of the post. */
const unskilled = (member: Member) =>
  member.skillsetVersion === undefined && !member.prompt?.trim() && !member.customSkills?.length && !skillIds(member).length;
export function localizeTeam(data: Directory, language: Language): Directory {
  const first = officerOf(data)?.id;
  const members = data.members.map((member) => {
    const m =
      member.id === first && unskilled(member) ? { ...member, skills: officerSkills(), skillsetVersion: 2 } : member;
    if (m.kind === "human") {
      if (!["Captain", "Капитан", "Capitão", "Member", "Участник", "Membro"].includes(m.role)) return m;
      const role =
        m.id === "captain"
          ? { en: "Captain", ru: "Капитан", "pt-BR": "Capitão" }
          : { en: "Member", ru: "Участник", "pt-BR": "Membro" };
      return { ...m, role: role[language] };
    }
    // The role the ship gave the first officer follows the interface language; one written by hand stays.
    const given = m.id === OFFICER_ID && Object.values(standard).some((rows) => rows[0]![1] === m.role);
    return given ? { ...m, role: standard[language][0]![1]! } : m;
  });
  // F06: an agent with no profile gets one by its skills when it is read; nothing is saved here.
  return migrateProfiles({ ...data, members });
}
// With a team, the first officer gets a random portrait and a unique name
// from a single candidate() call. Without one, the localized default is used.
export function officer(language: Language, team?: Directory): Member {
  const [name, role] = standard[language][0]!;
  const picked = team ? candidate(team) : undefined;
  return {
    id: "mira",
    name: picked?.name ?? name!,
    role: role!,
    kind: "agent",
    skills: officerSkills(),
    skillsetVersion: 2,
    ...(picked ? { avatar: picked.avatar } : {}),
  };
}
export function initialTeam(): Directory {
  return {
    members: [{ id: "captain", kind: "human", name: "", role: "Captain" }],
    subscriptions: [],
    machines: [],
  };
}
// The static art viewer can display the original cast, but never invents
// connections or writes to an installation.
export function galleryCast(language: Language): Directory {
  const crew = castIds.map(
    (id, i): Member => ({ id, name: standard[language][i]![0]!, role: standard[language][i]![1]!, kind: "agent" }),
  );
  return { members: crew, subscriptions: [], machines: [] };
}
export function restoredCrew(data: Directory | null): Directory {
  if (
    !data ||
    !Array.isArray(data.members) ||
    !Array.isArray(data.subscriptions) ||
    !Array.isArray(data.machines)
  )
    return initialTeam();
  if (
    [...data.members, ...data.machines, ...data.subscriptions].some(
      (m) => !m || typeof m.id !== "string" || typeof m.name !== "string",
    )
  )
    return initialTeam();
  return data;
}

/**
 * The connection of a subscription. `gone` is who the host dismissed; they and the ones excluded on the server are
 * not brought back: an officer who has left is neither seated again nor bound, and then `bind` is false. The connection itself
 * is still made, and goes to `target`.
 */
export function confirmSubscription(
  data: Directory,
  item: Connection,
  profileId: string,
  language: Language,
  target?: string,
  gone: readonly string[] = [],
) {
  const same = data.subscriptions.find((c) => c.profileId === profileId && c.machineId === item.machineId);
  // F45: the project's threshold and reserve are the captain's settings; signing in again keeps them.
  // F100: a record that joins a subscription takes its threshold and switch.
  const { cap, reserveId } = same ?? item;
  // F100: a sign-in asked for as one more computer of a subscription; the record it was asked from is its key.
  const group = item.group ?? same?.group;
  const active = {
    ...item,
    id: same?.id ?? item.id,
    // One profile, one connection: choosing its profile again never renames it.
    name: same?.name ?? item.name,
    profileId,
    enabled: same ? true : item.enabled,
    ...(cap !== undefined && { cap }),
    ...(reserveId !== undefined && { reserveId }),
    ...(group && { group }),
  };
  const first = data.subscriptions.map((c) => (c.id === group && !c.group ? { ...c, group } : c));
  const subscriptions = put(first, active);
  const members = data.members.slice();
  const mira = officerOf(data) ?? members.find((m) => m.id === OFFICER_ID);
  const officerId = mira?.id ?? OFFICER_ID;
  // The same answer as goneIds(): dismissed here or excluded on the server (aboard.ts imports this file, so it is not called).
  const away = gone.includes(officerId) || !!mira?.excluded;
  const bind =
    active.enabled &&
    !away &&
    (!mira?.subscriptionId ||
      !data.subscriptions.some((c) => c.id === mira.subscriptionId && c.enabled && c.profileId));
  // Only a brand-new company elects the portrait; an existing officer is never re-elected, and one who left is not seated again.
  if (!mira && !away) members.push(officer(language, data));
  const assigned = members.map((m) =>
    (active.enabled && m.id === target) || (bind && m.id === officerId)
      ? bindMember(m, active, data.subscriptions.find((c) => c.id === m.subscriptionId))
      : m,
  );
  // A hire waits for its subscription's sign-in: it goes to the one that the record holds now.
  const hiring = data.hiring?.map((hire) =>
    hire.person.subscriptionId === active.id ? { ...hire, profileId } : hire,
  );
  return { directory: { ...data, members: assigned, subscriptions, ...(hiring && { hiring }) }, bind };
}
export function activeAccount(team: Directory, member?: Member) {
  const account = team.subscriptions.find((s) => !!member?.subscriptionId && s.id === member.subscriptionId);
  if (
    !account?.profileId ||
    !account.enabled ||
    !team.machines.some((m) => m.online && m.id === account.machineId)
  )
    return;
  return account;
}

export function canReportTo(directory: Directory, person: string, manager: string) {
  const { members } = directory;
  if (person === officerOf(directory)?.id || person === manager) return false;
  const visited = new Set([person]);
  const people = new Map(members.map((member) => [member.id, member]));
  if (people.get(manager)?.excluded) return false;
  let current: string | undefined = manager;
  while (current) {
    const member = people.get(current);
    if (!member || member.kind !== "agent" || visited.has(current)) return false;
    visited.add(current);
    current = member.managerId;
  }
  return true;
}
