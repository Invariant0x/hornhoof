import type { Member } from "@contract";
import type { Language } from "#locale";
import catalog from "../../contract/skill-catalog.json";
import { WATCH_SKILL } from "./duties";
import { profileInstructions } from "./profiles";

type Custom = NonNullable<Member["customSkills"]>[number];
export type Skill = Custom & { group: string; search: string };
export type SkillLibraryEntry = { id: string; label: string; source: "catalog" | "project"; instruction?: string };
const fold = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");
export const maxCustomSkills = 24;
export const maxAgentPrompt = 12000;
const PRIVILEGED_SKILL_IDS = new Set([
  WATCH_SKILL,
  "ops-task-manager",
  "ops-schedule",
  "ops-meeting",
  "goal-discovery",
]);
export function isPrivilegedSkillId(raw: string): boolean {
  const key = fold(raw);
  return PRIVILEGED_SKILL_IDS.has(key) || key.startsWith("mission-");
}
const aliases = new Map<string, string>();
for (const row of catalog)
  for (const name of [row.id, row.en[0], row.ru[0], row["pt-BR"][0]]) {
    if (name) aliases.set(fold(name), row.id);
  }
export function resolveCatalogSkillId(raw: string): string | undefined {
  return aliases.get(fold(raw));
}
export function skillLibraryOptions(language: Language): SkillLibraryEntry[] {
  return catalog
    .filter((row) => !isPrivilegedSkillId(row.id))
    .map((row) => ({
      id: row.id,
      label: row[language][0] ?? row.en[0]!,
      source: "catalog" as const,
    }));
}

export function reservedSkillName(member: Member, label: string) {
  const name = fold(label);
  return (
    aliases.has(name) ||
    member.customSkills?.some((s) => fold(s.label) === name || fold(s.id) === name) ||
    skillIds(member).some((id) => fold(id) === name)
  );
}

export function skillIds(member: Member): string[] {
  const custom = new Map(
    (member.customSkills ?? []).flatMap(
      (s) =>
        [
          [fold(s.label), s.id],
          [fold(s.id), s.id],
        ] as const,
    ),
  );
  const ids = (member.skills ?? []).map((raw) => {
    const key = fold(raw);
    return aliases.get(key) ?? custom.get(key) ?? raw.trim();
  });
  return [...new Set(ids.filter(Boolean))];
}

export function listSkills(member: Member, language: Language): Skill[] {
  const entries = catalog.map((row) => ({
    id: row.id,
    label: row[language][0]!,
    instruction: row[language][1]!,
    group: row.group,
    search: fold([row.en[0], row.ru[0], row["pt-BR"][0], row[language][1], row.id].join(" ")),
  }));
  const ids = new Set(entries.map((s) => s.id));
  for (const custom of member.customSkills ?? [])
    if (!ids.has(custom.id)) {
      entries.push({
        ...custom,
        group: "custom",
        search: fold(custom.label + " " + custom.instruction),
      });
      ids.add(custom.id);
    }
  // Preserve pre-catalog skills a person named themselves. Their names
  // are searchable and reversible even when there was no instruction.
  for (const id of skillIds(member))
    if (!ids.has(id)) {
      entries.push({ id, label: id, instruction: "", group: "custom", search: fold(id) });
    }
  return entries;
}

export function matchesSkill(skill: Skill, query: string) {
  return skill.search.includes(fold(query));
}

/** The agent's instructions: its own prompt, then one short instruction per chosen profile, then its skills. */
export function agentPrompt(member: Member, language: Language): string {
  if (member.kind !== "agent") return "";
  const catalogById = new Map(listSkills(member, language).map((entry) => [entry.id, entry]));
  const instructions = skillIds(member).map((id) => {
    const skill = catalogById.get(id);
    if (!skill) return "";
    return [skill.label, skill.instruction.trim()].filter(Boolean).join("\n");
  });
  return [member.prompt?.trim(), ...profileInstructions(member.profiles, language), ...instructions].filter(Boolean).join("\n\n");
}

export type SkillProblem = "missing" | "maxCustom" | "duplicate";
type SkillDraft = { id?: string; label: string; instruction: string };

/** Writes one skill of an agent: a new one, its own one changed, or a catalog skill as its own copy (the catalog stays
 * the same for every agent; the copy takes the place of the catalog skill). The edited skill ends up enabled. */
export function editSkill(
  member: Member,
  draft: SkillDraft,
  newId: string,
  ownMark: string,
): Pick<Member, "skills" | "customSkills"> | SkillProblem {
  const label = draft.label.trim();
  const instruction = draft.instruction.trim();
  if (!label || !instruction) return "missing";
  const customs = member.customSkills ?? [];
  const active = skillIds(member);
  const own = customs.find((skill) => skill.id === draft.id);
  if (own) {
    const rest = { ...member, customSkills: customs.filter((s) => s.id !== own.id), skills: active.filter((id) => id !== own.id) };
    if (reservedSkillName(rest, label)) return "duplicate";
    return {
      customSkills: customs.map((s) => (s.id === own.id ? { id: own.id, label, instruction } : s)),
      skills: active.includes(own.id) ? active : [...active, own.id],
    };
  }
  if (customs.length >= maxCustomSkills) return "maxCustom";
  const name = draft.id && reservedSkillName(member, label) ? `${label} (${ownMark})` : label;
  if (reservedSkillName(member, name)) return "duplicate";
  const replaced = draft.id && active.includes(draft.id) ? active.map((id) => (id === draft.id ? newId : id)) : [...active, newId];
  return { customSkills: [...customs, { id: newId, label: name, instruction }], skills: replaced };
}
