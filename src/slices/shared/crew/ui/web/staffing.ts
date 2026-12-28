import type { Connection, Directory, Member } from "@contract";
import type { Language } from "#locale";
import { OFFICER_ID, officerOf } from "./aboard";
import { candidate, female } from "./avatars";
import { bindMember, put } from "./directory";
import { migrateProfiles } from "./migrate";
import { agentPrompt, skillIds } from "./skills";

// Legacy table: used only to recognise and migrate members of existing
// installations. New companies never receive these rows.
const roles = [
  ["mira", "Мира", "Координатор команды"],
  ["tech", "Лев", "Специалист по рискам"],
  ["diner", "Лина", "Аналитик рынка"],
  ["cook", "Ян", "Разработчик iOS"],
  ["botanist", "Эли", "Исследователь"],
  ["engineer", "Дамир", "Разработчик Android"],
];
const skills: Record<string, string[]> = {
  mira: ["Планирование", "Координация", "Контроль качества"],
  tech: ["Оценка рисков", "Контроль качества"],
  diner: ["Статистика", "Обзор рынка"],
  cook: ["Интерфейсы", "Вёрстка"],
  botanist: ["Поиск источников", "Проверка фактов"],
  engineer: ["API", "Базы данных"],
};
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
  ru: roles.map(([, name, role]) => [name!, role!]),
};
const initialSkills = ["ops-work-planning", "ops-team-coordination", "ops-quality-control"];
const previousOfficerSkills = [
  "mission-dialogue",
  "mission-scope",
  "mission-research",
  "mission-team",
  "mission-display",
  "mission-steward",
];
function sameSkills(current: readonly string[], expected: readonly string[]) {
  return current.length === expected.length && expected.every((id) => current.includes(id));
}
function defaultOfficer(member: Member) {
  if (member.prompt?.trim() || member.customSkills?.length) return false;
  const current = skillIds(member);
  if (member.skillsetVersion === undefined) {
    return !current.length || sameSkills(current, initialSkills) || sameSkills(current, previousOfficerSkills);
  }
  return member.skillsetVersion === 1 && sameSkills(current, previousOfficerSkills);
}
function officerSkills() {
  return [...previousOfficerSkills, "ops-schedule", "ops-meeting"];
}
// Upgrade the original first officer using the first free matching atlas tile.
function legacyPortrait(taken: ReadonlySet<number | undefined>) {
  for (let id = 0; id < 100; id++) if (female(id) && !taken.has(id)) return id;
  return 0;
}
export function localizeTeam(data: Directory, language: Language): Directory {
  const taken = new Set(data.members.map((x) => x.avatar));
  const first = officerOf(data)?.id;
  const members = data.members.map((member) => {
    const m =
      member.id === first && defaultOfficer(member)
        ? { ...member, skills: officerSkills(), skillsetVersion: 2 }
        : member;
    if (m.kind === "human") {
      if (!["Captain", "Капитан", "Capitão", "Member", "Участник", "Membro"].includes(m.role)) return m;
      const role =
        m.id === "captain"
          ? { en: "Captain", ru: "Капитан", "pt-BR": "Capitão" }
          : { en: "Member", ru: "Участник", "pt-BR": "Membro" };
      return { ...m, role: role[language] };
    }
    const idx = roles.findIndex(([id]) => m.id === id);
    if (idx < 0) return m;
    const value = standard[language][idx]!;
    // A member with a stored portrait owns a fixed name: it never follows the UI language.
    const fixedName = m.avatar !== undefined || !!m.photo;
    return {
      ...m,
      ...(m.id === "mira" && !fixedName ? { avatar: legacyPortrait(taken) } : {}),
      name:
        !fixedName && Object.values(standard).some((rows) => rows[idx]?.[0] === m.name) ? value[0]! : m.name,
      role: Object.values(standard).some((rows) => rows[idx]?.[1] === m.role) ? value[1]! : m.role,
    };
  });
  const subscriptions = data.subscriptions.map((s) =>
    s.provider === "ChatGPT" && /^(?:chatgpt)?$/i.test(s.name.trim()) ? { ...s, provider: "Codex", name: "Codex" } : s,
  );
  // F06: an old crew gets its profiles when it is read; nothing is saved here.
  return migrateProfiles({ ...data, members, subscriptions });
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
  const crew = roles.map(
    ([id], i): Member => ({
      id: id!,
      name: standard[language][i]![0]!,
      role: standard[language][i]![1]!,
      kind: "agent",
    }),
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
  const legacy = ["Старпом", "Техник · контроль риска", "Аналитик", "Повар", "Ботаник", "Инженер"];
  for (const [i, [id, , role]] of roles.entries()) {
    const item = data.members.find((m) => m.id === id);
    if (item && item.role === legacy[i]) item.role = role!;
  }
  for (const m of data.members) if (m.kind === "agent") m.skills ??= skills[m.id];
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
/** Who the agent is by name and role comes with the letter from the inbox; the page adds only its own words. */
export const agentContext = (member: Member) => agentPrompt(member, "en");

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
export function leaders(directory: Directory) {
  const { members } = directory;
  const first = officerOf(directory)?.id;
  const managers = new Set(members.map((member) => member.managerId).filter(Boolean));
  return members.filter((member) => member.kind === "agent" && (member.id === first || managers.has(member.id))).map((member) => member.id);
}
