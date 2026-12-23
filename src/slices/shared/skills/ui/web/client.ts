import { api, ApiError } from "#api";
import type { Language } from "#locale";

export const DEFAULT_ENDPOINT = "/api/shared/skills";

export type BlockKind = "signal" | "condition" | "action" | "constraint";

export type LocalizedText = {
  en: string;
  ru: string;
  "pt-BR": string;
};

export type BlockDef = {
  id: string;
  gameId: string;
  kind: BlockKind;
  category: string;
  title: LocalizedText;
  instruction: LocalizedText;
  supportsThreshold: boolean;
  defaultThreshold?: number;
  firstOfficerDefault?: boolean;
};

export type BlockRef = {
  blockId: string;
  gameId?: string;
  enabled: boolean;
  threshold?: number;
  note?: string;
};

export type InstructionBlock = {
  id: string;
  title: string;
  text: string;
  enabled: boolean;
};

export type ComposedSkill = {
  id: string;
  gameId: string;
  name: string;
  description: string;
  agentId?: string | null;
  enabled: boolean;
  builtIn: boolean;
  signal: BlockRef;
  condition: BlockRef;
  action: BlockRef;
  constraints: BlockRef[];
  instructionBlocks: InstructionBlock[];
  customInstruction: string;
  updatedAt: number;
  updatedBy: string;
};

export type SkillDraft = {
  gameId?: string;
  name: string;
  description: string;
  agentId?: string | null;
  enabled: boolean;
  signal: BlockRef;
  condition: BlockRef;
  action: BlockRef;
  constraints: BlockRef[];
  instructionBlocks: InstructionBlock[];
  customInstruction: string;
};

export type SkillTemplate = {
  id: string;
  gameId: string;
  title: LocalizedText;
  summary: LocalizedText;
  signal: BlockRef;
  condition: BlockRef;
  action: BlockRef;
  constraints: BlockRef[];
  instructionBlocks: InstructionBlock[];
};

export type SkillsState = {
  revision: number;
  gameId: string;
  paused: boolean;
  catalog: BlockDef[];
  templates: SkillTemplate[];
  skills: ComposedSkill[];
};

export type PromptBlockEntry = {
  skillId: string;
  skillName: string;
  blockId: string;
  kind: string;
  title: string;
  text: string;
};

export type PromptProjection = {
  agentId: string;
  language: Language;
  included: PromptBlockEntry[];
  excludedBlockIds: string[];
  compiledText: string;
};

export type EvalInput = {
  signalId: string;
  severity: number;
  overdueDays: number;
  blockedCount: number;
  materials: number;
  hasOwner: boolean;
  goalConfirmed: boolean;
  paused: boolean;
  hasEvidence: boolean;
  requestedItems: number;
  contextNote: string;
};

export type EvalStep = {
  kind: BlockKind;
  blockId: string;
  title: string;
  enabled: boolean;
  passed: boolean;
  detail: string;
};

export type EvaluationReport = {
  status: "proposed" | "skipped" | "blocked";
  skillName: string;
  proposal: string;
  explanation: string;
  requiresCaptainApproval: boolean;
  rosterLocked: boolean;
  fingerprint: string;
  steps: EvalStep[];
};

export type MutationResponse = {
  revision: number;
  skill?: ComposedSkill;
  skills: ComposedSkill[];
};

export function pickText(text: LocalizedText, lang: Language): string {
  return text[lang] || text.en;
}

export async function fetchSkillsState(
  endpoint = DEFAULT_ENDPOINT,
  signal?: AbortSignal,
): Promise<SkillsState> {
  return api<SkillsState>(endpoint, { signal });
}

export async function fetchPromptProjection(
  agentId: string,
  lang: Language,
  endpoint = DEFAULT_ENDPOINT,
  signal?: AbortSignal,
): Promise<PromptProjection> {
  const qs = new URLSearchParams({ agentId, lang }).toString();
  return api<PromptProjection>(`${endpoint}/prompt?${qs}`, { signal });
}

export async function fetchAgentSkillInstructions(
  agentId: string,
  lang: Language,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<string> {
  if (!agentId.trim()) return "";
  const projection = await fetchPromptProjection(agentId, lang, endpoint, signal);
  if (typeof projection?.compiledText !== "string") {
    throw new ApiError(502, "Не удалось получить инструкции блоков навыков агента.");
  }
  return projection.compiledText.trim();
}

export type ProjectSkillBlock = {
  id: string;
  label: string;
  source: "project";
  instruction: string;
};

export async function listProjectSkillBlocks(
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<ProjectSkillBlock[]> {
  const state = await fetchSkillsState(endpoint, signal);
  const list = Array.isArray(state?.skills) ? state.skills : [];
  return list
    // A skill assigned to an agent reaches that agent through its request (`/prompt`); the library offers only the
    // unassigned ones, so a chosen block never goes into one request twice.
    .filter((skill) => skill && skill.enabled && !skill.builtIn && !skill.agentId && skill.name.trim())
    .map((skill) => {
      const blocks = (skill.instructionBlocks ?? [])
        .filter((block) => block.enabled)
        .map((block) => [block.title.trim(), block.text.trim()].filter(Boolean).join("\n"))
        .filter(Boolean);
      const instruction = [...blocks, skill.customInstruction?.trim(), skill.description?.trim()]
        .filter(Boolean)
        .join("\n\n")
        .slice(0, 2400);
      return {
        id: `project-${skill.id}`,
        label: skill.name.trim(),
        source: "project" as const,
        instruction,
      };
    });
}

export async function createSkill(
  skill: SkillDraft,
  expectedRevision: number,
  endpoint = DEFAULT_ENDPOINT,
): Promise<MutationResponse> {
  return api<MutationResponse>(`${endpoint}/skills`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, skill }),
  });
}

export async function updateSkill(
  id: string,
  skill: SkillDraft,
  expectedRevision: number,
  endpoint = DEFAULT_ENDPOINT,
): Promise<MutationResponse> {
  return api<MutationResponse>(`${endpoint}/skills/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify({ expectedRevision, skill }),
  });
}

export async function deleteSkill(
  id: string,
  expectedRevision: number,
  endpoint = DEFAULT_ENDPOINT,
): Promise<MutationResponse> {
  const qs = new URLSearchParams({ expectedRevision: String(expectedRevision) }).toString();
  return api<MutationResponse>(`${endpoint}/skills/${encodeURIComponent(id)}?${qs}`, {
    method: "DELETE",
  });
}

export async function evaluateSkillRequest(
  payload: { skillId?: string; draft?: SkillDraft; input: EvalInput; lang: Language },
  endpoint = DEFAULT_ENDPOINT,
): Promise<EvaluationReport> {
  return api<EvaluationReport>(`${endpoint}/evaluate`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function isConflictError(error: unknown): boolean {
  return error instanceof ApiError && error.status === 409;
}

export function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
}
