import type { Brief, Connection, Directory, Member } from "@contract";
import type { Language } from "#locale";
import { candidate, female } from "./avatars";
import { bindMember, put } from "./directory";
import { WATCH_SKILL, declineDuties, dutyOf } from "./duties";
import { migrateProfiles } from "./migrate";
import { profileOf } from "./profiles";
import { agentPrompt, isPrivilegedSkillId, maxCustomSkills, resolveCatalogSkillId, skillIds, type SkillLibraryEntry } from "./skills";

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
  const members = data.members.map((m) => {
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
      ...(m.id === "mira" && defaultOfficer(m) ? { skills: officerSkills(), skillsetVersion: 2 } : {}),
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
  const { cap, reserveId } = same ?? {};
  // F100: a sign-in asked for as one more computer of a subscription; the record it was asked from is its key.
  const group = item.group ?? same?.group;
  const active = {
    ...item,
    id: same?.id ?? item.id,
    // One profile, one connection: choosing its profile again never renames it.
    name: same?.name ?? item.name,
    profileId,
    enabled: true,
    ...(cap !== undefined && { cap }),
    ...(reserveId !== undefined && { reserveId }),
    ...(group && { group }),
  };
  const first = data.subscriptions.map((c) => (c.id === group && !c.group ? { ...c, group } : c));
  const subscriptions = put(first, active);
  const members = data.members.slice();
  const mira = members.find((m) => m.id === "mira");
  // The same answer as goneIds(): dismissed here or excluded on the server (aboard.ts imports this file, so it is not called).
  const away = gone.includes("mira") || !!mira?.excluded;
  const bind =
    !away &&
    (!mira?.subscriptionId ||
      !data.subscriptions.some((c) => c.id === mira.subscriptionId && c.enabled && c.profileId));
  // Only a brand-new company elects the portrait; an existing officer is never re-elected, and one who left is not seated again.
  if (!mira && !away) members.push(officer(language, data));
  const assigned = members.map((m) =>
    m.id === target || (bind && m.id === "mira") ? bindMember(m, active) : m,
  );
  return { directory: { ...data, members: assigned, subscriptions }, bind };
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
export function agentContext(member: Member, language: Language) {

  return [
    `You are ${member.name}, ${member.role}. Use the language chosen by the user throughout this conversation. If no preference was expressed, match their message. UI locale ${language} is only a fallback.`,
    agentPrompt(member, "en"),
  ]
    .filter(Boolean)
    .join("\n");
}

const RAW_ID_RE = /^[a-z0-9]+(?:[-_:.][a-z0-9]+)*$/i;
const foldSkill = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");

function buildCustomSkillPool(data: Directory, projectSkills?: readonly SkillLibraryEntry[]) {
  const pool = new Map<string, NonNullable<Member["customSkills"]>[number]>();
  const register = (id: string, label: string, instruction: string) => {
    const cleanId = id.trim();
    const cleanLabel = label.trim();
    if (!cleanId || !cleanLabel || isPrivilegedSkillId(cleanId)) return;
    const entry = { id: cleanId, label: cleanLabel, instruction: instruction.trim().slice(0, 2400) };
    if (!pool.has(foldSkill(cleanLabel))) pool.set(foldSkill(cleanLabel), entry);
    if (!pool.has(foldSkill(cleanId))) pool.set(foldSkill(cleanId), entry);
  };
  for (const item of projectSkills ?? []) {
    if (item.source === "project") register(item.id, item.label, item.instruction ?? "");
  }
  for (const member of data.members) {
    for (const custom of member.customSkills ?? []) {
      register(custom.id, custom.label, custom.instruction);
    }
  }
  return pool;
}

function resolveHiredSkills(
  rawSkills: readonly string[] | undefined,
  data: Directory,
  projectSkills?: readonly SkillLibraryEntry[],
) {
  const customPool = buildCustomSkillPool(data, projectSkills);
  const skills: string[] = [];
  const customSkills: NonNullable<Member["customSkills"]> = [];
  const seenSkills = new Set<string>();
  const seenCustom = new Set<string>();
  const addSkill = (value: string) => {
    const key = foldSkill(value);
    if (!key || seenSkills.has(key)) return;
    seenSkills.add(key);
    skills.push(value);
  };
  for (const raw of rawSkills ?? []) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    if (foldSkill(trimmed) === WATCH_SKILL) {
      addSkill(WATCH_SKILL);
      continue;
    }
    if (isPrivilegedSkillId(trimmed)) continue;
    const catalogId = resolveCatalogSkillId(trimmed);
    if (catalogId) {
      if (!isPrivilegedSkillId(catalogId)) addSkill(catalogId);
      continue;
    }
    const custom = customPool.get(foldSkill(trimmed));
    if (custom) {
      if (!seenCustom.has(custom.id) && customSkills.length < maxCustomSkills) {
        seenCustom.add(custom.id);
        customSkills.push(custom);
      }
      addSkill(custom.id);
      continue;
    }
    if (!RAW_ID_RE.test(trimmed)) addSkill(trimmed);
  }
  return { skills, ...(customSkills.length ? { customSkills } : {}) };
}

/** F06 P4: the profiles the plan chose for a hire (Brief.roleProfiles), as catalog ids once each; never the coordination. */
function withPlanProfiles(member: Member, chosen: readonly string[] = []): Member {
  const profiles = [...new Set(chosen)].filter((id) => !!profileOf(id) && !profileOf(id)?.officerOnly);
  return profiles.length ? { ...member, profiles } : member;
}

export function staffPlan(
  data: Directory,
  plan: Brief,
  projectSkills?: readonly SkillLibraryEntry[],
): Directory {
  const fallback = data.members.find((m) => m.id === "mira")?.subscriptionId;
  const members = data.members.slice();
  for (const { subscriptionId, ...planned } of plan.roles) {
    // F91: a plan never assigns a lead, whatever its JSON carries; only the duty role reports
    // to the first officer (defaults below), until the captain decides otherwise.
    const { managerId: _lead, ...role }: Partial<Member> & Brief["roles"][number] = planned;
    if (members.some((m) => m.id === role.id)) throw Error("Duplicate crew member");
    const resolved = resolveHiredSkills(role.skills, data, projectSkills);
    const duty = dutyOf(resolved.skills);
    // Defaults come first; the role's own fields (id, role, skills, subscription) follow them.
    const defaults: Partial<Member> = {
      skillsetVersion: 3,
      ...(duty?.department ? { department: duty.department } : {}),
      ...(duty?.reportsToOfficer && members.some((m) => m.id === "mira") ? { managerId: "mira" } : {}),
    };
    // A role from the plan gives only its own fields: nothing else its JSON carries reaches the member.
    const agent: Member = withPlanProfiles({
      ...candidate({ ...data, members }),
      ...defaults,
      id: role.id,
      role: role.role,
      ...resolved,
      kind: "agent",
      subscriptionId: subscriptionId ?? fallback,
    }, plan.roleProfiles?.[role.id]);
    const sub = activeAccount(data, agent);
    if (!sub) throw Error("Assigned subscription unavailable");
    members.push(bindMember(agent, sub));
  }
  return declineDuties({ ...data, members }, plan.declinedDuties ?? []);
}

export function canReportTo(members: readonly Member[], person: string, manager: string) {
  if (person === "mira" || person === manager) return false;
  const visited = new Set([person]);
  const people = new Map(members.map((member) => [member.id, member]));
  let current: string | undefined = manager;
  while (current) {
    const member = people.get(current);
    if (!member || member.kind !== "agent" || visited.has(current)) return false;
    visited.add(current);
    current = member.managerId;
  }
  return true;
}
export function leaders(members: readonly Member[]) {
  const managers = new Set(members.map((member) => member.managerId).filter(Boolean));
  return members.filter((member) => member.kind === "agent" && (member.id === "mira" || managers.has(member.id))).map((member) => member.id);
}
