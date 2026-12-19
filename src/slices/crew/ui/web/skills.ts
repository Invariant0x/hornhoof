import type { Member } from "@contract";
import type { Language } from "#locale";
import catalog from "../../contract/skill-catalog.json";

type Custom = NonNullable<Member["customSkills"]>[number];
export type Skill = Custom & { group: string; search: string };
export type SkillLibraryEntry = { id: string; label: string; source: "catalog" | "project"; instruction?: string };
const fold = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");
export const maxCustomSkills = 24;
export const maxAgentPrompt = 12000;
const PRIVILEGED_SKILL_IDS = new Set([
  "ops-task-watch",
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

export function agentPrompt(member: Member, language: Language): string {
  if (member.kind !== "agent") return "";
  const catalogById = new Map(listSkills(member, language).map((entry) => [entry.id, entry]));
  const instructions = skillIds(member).map((id) => {
    const skill = catalogById.get(id);
    if (!skill) return "";
    return [skill.label, skill.instruction.trim()].filter(Boolean).join("\n");
  });
  return [member.prompt?.trim(), ...instructions].filter(Boolean).join("\n\n");
}
