import duties from "../../../crew/contract/duties.json";
export const fold = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е").replace(/\s+/gu, " ");

// Canonical role and skill hygiene for first-officer proposals.
// Keeps Captain / First Officer mapping reliable across EN / RU / PT-BR and
// keeps internal identifiers and privileged names out of skill labels.

export const RESERVED_SKILL_IDS = new Set([
  ...duties.map((duty) => duty.skill),
  "ops-schedule",
  "ops-meeting",
  "mission-dialogue",
  "goal-discovery",
  "mission-scope",
  "mission-research",
  "mission-team",
  "mission-display",
  "mission-steward",
]);

// Localized names of privileged operational and mission skills that grant
// scheduling, meeting-summon, duty-watch or mission rights in
// crew/skill-catalog.json. Models must not smuggle these rights into new hires
// via plain labels either.
const PRIVILEGED_SKILL_LABELS = new Set([
  "safety watch",
  "дежурный контроль",
  "plantao de seguranca",
  "architecture check",
  "проверка архитектуры",
  "verificacao de arquitetura",
  "work schedule",
  "расписание работы",
  "agenda de trabalho",
  "team meetings",
  "совещания команды",
  "reunioes da equipe",
  "goal discovery",
  "выяснение цели",
  "descoberta do objetivo",
  "ambition and milestones",
  "масштаб замысла",
  "ambicao e etapas",
  "review supplied materials",
  "разбор материалов",
  "revisao de materiais",
  "team design",
  "подбор команды",
  "composicao da equipe",
  "project dashboard",
  "сводка по цели",
  "painel do projeto",
  "crew welfare",
  "забота об экипаже",
  "bem estar da tripulacao",
]);

const INTERNAL_ID =
  /^(?:(?:custom|tpl|sk|skill|sig|cond|act|cst|eng|ops|mission|research|markets|analytics|role|agent|member|user|usr|sub|acct|account|profile|prof|machine|req|ltr|task|goal|subgoal|branch|crew)[-_][a-z0-9_-]+|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i;

const NON_WORD_ONLY = /^[\d\p{P}\p{S}\s]+$/u;

// Fold Latin diacritics (e.g. capitão -> capitao, função -> funcao) and Cyrillic ё -> е
// while leaving Cyrillic й and other letters intact.
export function normalizeRoleKey(value: string): string {
  const base = fold(value)
    .replace(/ё/g, "е")
    .replace(/[àáâãäå]/g, "a")
    .replace(/[èéêë]/g, "e")
    .replace(/[ìíîï]/g, "i")
    .replace(/[òóôõö]/g, "o")
    .replace(/[ùúûü]/g, "u")
    .replace(/ç/g, "c")
    .replace(/ñ/g, "n");
  return base
    .replace(/[_\-–—]+/g, " ")
    .replace(/[.,:;!?]+$/g, "")
    .replace(/\s+/gu, " ")
    .trim();
}

export function cleanRoleLabel(value: string): string {
  return value
    .normalize("NFC")
    .replace(/_+/g, " ")
    .replace(/\s+/gu, " ")
    .trim()
    .replace(/(?<=[\p{L}\p{N}]{2})[.,:;]+$/u, "")
    .trim();
}

export function isReservedSkillId(value: string): boolean {
  const folded = fold(value);
  if (!folded || NON_WORD_ONLY.test(folded)) return true;
  if (RESERVED_SKILL_IDS.has(folded)) return true;
  const normalized = normalizeRoleKey(value);
  if (PRIVILEGED_SKILL_LABELS.has(normalized)) return true;
  const compact = folded.replace(/\s+/g, "-");
  const tight = folded.replace(/\s+/g, "");
  if (RESERVED_SKILL_IDS.has(compact) || RESERVED_SKILL_IDS.has(tight)) return true;
  if (tight.startsWith("mission-") || tight.startsWith("mission_")) return true;
  if (INTERNAL_ID.test(tight)) return true;
  return false;
}

const CAPTAIN_ALIASES = new Set([
  "captain",
  "the captain",
  "owner",
  "project owner",
  "team owner",
  "human",
  "user",
  "you",
  "captain human",
  "captain owner",
  "captain user",
  "капитан",
  "капитан команды",
  "капитан корабля",
  "капитан проекта",
  "владелец",
  "владелец проекта",
  "пользователь",
  "человек",
  "вы",
  "capitao",
  "o capitao",
  "capita",
  "a capita",
  "capitao da equipe",
  "capitao do projeto",
  "dono",
  "dona",
  "dono do projeto",
  "dona do projeto",
  "proprietario",
  "proprietaria",
  "usuario",
  "usuaria",
  "humano",
  "voce",
]);

const OFFICER_ALIASES = new Set([
  "mira",
  "first officer",
  "the first officer",
  "first mate",
  "1st officer",
  "1st mate",
  "chief officer",
  "chief mate",
  "executive officer",
  "xo",
  "coordinator",
  "the coordinator",
  "team coordinator",
  "project coordinator",
  "lead coordinator",
  "старпом",
  "старший помощник",
  "старший помощник капитана",
  "первый помощник",
  "первый помощник капитана",
  "первый офицер",
  "старший офицер",
  "помощник капитана",
  "главный помощник",
  "координатор",
  "координатор команды",
  "координатор проекта",
  "primeiro oficial",
  "primeira oficial",
  "imediato",
  "imediata",
  "o imediato",
  "a imediata",
  "primeiro imediato",
  "primeira imediata",
  "segundo em comando",
  "coordenador",
  "coordenadora",
  "coordenador de equipe",
  "coordenadora de equipe",
  "coordenador da equipe",
  "coordenadora da equipe",
  "coordenador do projeto",
  "coordenadora do projeto",
]);

function actorOf(key: string): "captain" | "officer" | undefined {
  if (CAPTAIN_ALIASES.has(key)) return "captain";
  if (OFFICER_ALIASES.has(key)) return "officer";
  return undefined;
}

const COMPOUND_SPLIT = /\s*(?:\/|&|\+|,|;)\s*|\s+(?:and|or|и|или|e|ou)\s+/iu;

/** Whose role the words name; a confusion of the two, or neither, is an ordinary specialist. */
export function classifyRole(raw: string): "captain" | "officer" | undefined {
  const label = cleanRoleLabel(raw);
  // A trailing clarification like "Captain (you)" or "First Officer (Nova)".
  const paren = /^([^(]+?)\s*\(([^()]+)\)$/u.exec(label);
  const head = paren ? paren[1]! : label;

  const full = actorOf(normalizeRoleKey(label));
  if (full) return full;
  const named = actorOf(normalizeRoleKey(head));
  if (named) {
    // "Captain (First Officer)" is a role confusion.
    const noted = paren ? actorOf(normalizeRoleKey(paren[2]!)) : undefined;
    return noted && noted !== named ? undefined : named;
  }
  // "Captain / Owner" is one actor; "Captain / Analyst" and "Captain & First Officer" are not.
  const actors = head
    .split(COMPOUND_SPLIT)
    .map((part) => normalizeRoleKey(part))
    .filter(Boolean)
    .map(actorOf);
  return actors.length > 1 && new Set(actors).size === 1 ? actors[0] : undefined;
}
