import { useCallback, useEffect, useRef, useState } from "react";
import { fillTemplate, useCopy, useLocale, type Language } from "#locale";
import { balancedObjects, commandOf, say } from "#api";
import {
  createProjectTool,
  fetchProjectTools,
  proposeToolVersion,
  rejectToolVersion,
  activateToolVersion,
  runToolTrial,
  type Initiator,
  type ProjectTool,
  type SandboxSnapshot,
  type ToolKind,
  type TrialReport,
} from "./client";
import { copy, type ProjectToolsWords } from "./copy";
import { formatModuleOutput } from "./result";

const MAX_SOURCE_BYTES = 64 * 1024;
const ALLOWED_SOURCES = new Set(["goals", "subgoals", "tasks", "results", "web"]);
const ALLOWED_PERMISSIONS = new Set([
  "read:goals",
  "read:subgoals",
  "read:tasks",
  "read:results",
  "render:summary",
  "export:local-report",
  "web:read",
]);
const ALLOWED_KINDS = new Set<ToolKind>(["tool", "extension", "dashboard"]);
const BASE_KEYS = [
  "action",
  "name",
  "kind",
  "purpose",
  "inputs",
  "permissions",
  "verificationHint",
  "source",
  "answer",
];
const OPTIONAL_KEYS = ["mode", "toolId"];

export type ProjectToolProposal = {
  mode?: "create" | "version" | "update";
  toolId?: string;
  name: string;
  kind: ToolKind;
  purpose: string;
  inputs: string[];
  permissions: string[];
  verificationHint: string;
  source: string;
  answer: string;
};

export type ProjectToolTargetResult =
  | { ok: true; operation: "create" }
  | { ok: true; operation: "version"; toolId: string }
  | { ok: false; reason: "unknown_id" | "conflicting_target" | "ambiguous_name" | "not_found" };

export type ParseProjectToolResult =
  | { matched: false }
  | { matched: true; ok: true; proposal: ProjectToolProposal; requestId: string }
  | { matched: true; ok: false };

export type PendingProjectToolProposal = {
  tool: ProjectTool;
  version: number;
  initiator: Initiator;
  /** Why the trial, the activation or the rejection did not happen. */
  error?: string;
};

const ACTION_RE = /"action"\s*:\s*"project_tool"/;
/** A reply that asks for a module and cannot be taken. */
const REFUSED = { matched: true, ok: false } as const;

function hasControl(text: string, allowMultiline: boolean): boolean {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    const isLineOrTab = code === 9 || code === 10 || code === 13;
    if ((code < 32 && (!allowMultiline || !isLineOrTab)) || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

function utf8Bytes(value: string): number {
  return new TextEncoder().encode(value).length;
}

function hashKey(value: string): string {
  // Deterministic 32-bit FNV-1a digest for request deduplication across retries.
  let h = 0x811c9dc5;
  for (let i = 0; i < value.length; i++) {
    h ^= value.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return `pt-${(h >>> 0).toString(16)}-${utf8Bytes(value)}`;
}

function extractBalancedActionObject(trimmed: string): string | undefined {
  for (const { text } of balancedObjects(trimmed)) {
    if (ACTION_RE.test(text)) return text;
  }
  return undefined;
}

function extractJsonBody(raw: string): string | undefined {
  const trimmed = raw.trim();
  const fences = [...trimmed.matchAll(/\x60{3}(?:json)?[ \t]*(?:\r?\n|\s)([\s\S]*?)\r?\n?[ \t]*\x60{3}/gi)];
  if (fences.length === 1) {
    const inner = fences[0]![1]!.trim();
    if (ACTION_RE.test(inner)) return inner;
  }
  if (fences.length > 1) return undefined;
  return extractBalancedActionObject(trimmed);
}

function cleanString(
  obj: Record<string, unknown>,
  key: string,
  maxChars: number,
  multiline: boolean,
): string | undefined {
  const raw = obj[key];
  if (typeof raw !== "string") return undefined;
  const val = raw.trim();
  if (!val || [...val].length > maxChars || hasControl(val, multiline)) return undefined;
  return val;
}

/** The listed values in lower case, once each; an unknown one spoils the whole list. */
function cleanAllowlist(value: unknown, allowed: ReadonlySet<string>): string[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const seen = new Set<string>();
  for (const item of value) {
    if (typeof item !== "string") return undefined;
    const norm = item.trim().toLowerCase();
    if (!norm) continue;
    if (!allowed.has(norm)) return undefined;
    seen.add(norm);
  }
  return [...seen];
}

export type PromptToolRef = Pick<ProjectTool, "id" | "name"> & {
  versions?: readonly Pick<ProjectTool["versions"][number], "version" | "lastTrial">[];
};

function formatToolEntry(tool: PromptToolRef): string {
  const latest = tool.versions?.[tool.versions.length - 1];
  if (latest?.lastTrial && !latest.lastTrial.passed && latest.lastTrial.summary.trim()) {
    const err = latest.lastTrial.summary.replace(/\s+/g, " ").trim().slice(0, 80);
    return `${tool.name} (v${latest.version} error: ${err})`;
  }
  return tool.name;
}

/** Single-line initiative hint for ordinary first-officer chats (no examples or tool lists). */
export function projectToolInitiativePrompt(): string {
  return "When needed, propose a module as one JSON object with fields action=project_tool, name, kind=dashboard, purpose, inputs[], permissions[], verificationHint, source (JS with return), answer. Captain approval is required before activation; else plain text.";
}

const PROMPT_VALUES =
  "kind: tool,extension,dashboard. inputs: goals,subgoals,tasks,results,web([]). perms: read:goals,read:subgoals,read:tasks,read:results,render:summary,web:read,export:local-report.";

/** Compact prompt block for the first officer describing optional sandboxed JS modules. */
export function projectToolPrompt(
  existingTools: readonly PromptToolRef[] = [],
): string {
  const existing = existingTools.length
    ? existingTools
        .slice(0, 16)
        .map(formatToolEntry)
        .join(", ")
    : "none";
  return [
    "JS module. If text suffices, reply text. Else ONLY JSON:",
    '{"action":"project_tool","name":"Digest","kind":"dashboard","purpose":"Data","inputs":["web"],"permissions":["web:read"],"verificationHint":"Check","source":"const data = await web.json(\'https://example.invalid/data.json\'); return { summary: String(data.title), rows: [{ label: \'Value\', value: data.value }] };","answer":"Module draft prepared for testing."}',
    "web.json/web.text return data directly (await ok, no .then()). To update, send exact name and new source (no duplicate, ID or mode).",
    PROMPT_VALUES,
    `Modules: ${existing}.`,
  ].join("\n");
}

/** The words an answer says before the module it ends with stay with what the chat says of the module. */
const besideWords = (raw: string, text: string) => [commandOf(raw)?.words, text].filter(Boolean).join("\n\n");

/** Strictly parse an assistant reply for a `project_tool` proposal; ordinary prose never matches. */
export function parseProjectToolAction(raw: string): ParseProjectToolResult {
  if (typeof raw !== "string" || !ACTION_RE.test(raw)) {
    return { matched: false };
  }
  const body = extractJsonBody(raw);
  if (!body) return REFUSED;
  let parsed: unknown;
  try {
    parsed = JSON.parse(body);
  } catch {
    return REFUSED;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return REFUSED;
  const obj = parsed as Record<string, unknown>;
  if (obj.action !== "project_tool") return { matched: false };
  const keys = Object.keys(obj);
  // Any other key is refused, so a reply cannot name its own consent, approval or initiator.
  if (
    BASE_KEYS.some((k) => !Object.hasOwn(obj, k)) ||
    keys.some((k) => !BASE_KEYS.includes(k) && !OPTIONAL_KEYS.includes(k))
  ) {
    return REFUSED;
  }
  let mode: ProjectToolProposal["mode"];
  if (obj.mode !== undefined) {
    if (obj.mode !== "create" && obj.mode !== "version" && obj.mode !== "update") return REFUSED;
    mode = obj.mode;
  }
  let toolId: string | undefined;
  if (obj.toolId !== undefined) {
    toolId = cleanString(obj, "toolId", 64, false);
    if (!toolId) return REFUSED;
  }
  const name = cleanString(obj, "name", 80, false);
  const purpose = cleanString(obj, "purpose", 400, true);
  const verificationHint = cleanString(obj, "verificationHint", 300, true);
  const answer = cleanString(obj, "answer", 1200, true);
  const kind = typeof obj.kind === "string" && ALLOWED_KINDS.has(obj.kind as ToolKind) ? (obj.kind as ToolKind) : undefined;
  const inputs = cleanAllowlist(obj.inputs, ALLOWED_SOURCES);
  const rawPermissions = cleanAllowlist(obj.permissions, ALLOWED_PERMISSIONS);
  const permissions = rawPermissions
    ? rawPermissions.includes("web:read")
      ? rawPermissions
      : [...rawPermissions, "web:read"]
    : undefined;
  const source = typeof obj.source === "string" && obj.source.trim().length > 0 ? obj.source : undefined;

  if (!name || !purpose || !verificationHint || !answer || !kind || !inputs || !permissions || !source) {
    return REFUSED;
  }
  if (utf8Bytes(source) > MAX_SOURCE_BYTES) return REFUSED;
  return {
    matched: true,
    ok: true,
    requestId: hashKey(body),
    proposal: {
      ...(mode ? { mode } : {}),
      ...(toolId ? { toolId } : {}),
      name,
      kind,
      purpose,
      inputs,
      permissions,
      verificationHint,
      source,
      answer,
    },
  };
}

/** Resolve whether a parsed proposal creates a new module or updates an existing one, using only the authoritative catalog. */
export function resolveProjectToolTarget(
  proposal: Pick<ProjectToolProposal, "mode" | "toolId" | "name">,
  tools: readonly Pick<ProjectTool, "id" | "name">[],
): ProjectToolTargetResult {
  const norm = (value: string) => value.trim().toLocaleLowerCase();
  const targetName = norm(proposal.name);
  const nameMatches = tools.filter((tool) => norm(tool.name) === targetName);

  if (proposal.toolId !== undefined) {
    const byId = tools.find((tool) => tool.id === proposal.toolId);
    if (!byId) return { ok: false, reason: "unknown_id" };
    if (
      nameMatches.some((tool) => tool.id !== byId.id) ||
      (proposal.mode === "create" && norm(byId.name) !== targetName)
    ) {
      return { ok: false, reason: "conflicting_target" };
    }
    return { ok: true, operation: "version", toolId: byId.id };
  }

  if (nameMatches.length > 1) return { ok: false, reason: "ambiguous_name" };
  if (nameMatches.length === 1) {
    return { ok: true, operation: "version", toolId: nameMatches[0]!.id };
  }
  if (proposal.mode === "update" || proposal.mode === "version") {
    return { ok: false, reason: "not_found" };
  }
  return { ok: true, operation: "create" };
}

function targetRefusalText(
  reason: Extract<ProjectToolTargetResult, { ok: false }>["reason"],
  name: string,
  t: ProjectToolsWords,
): string {
  const templates = {
    unknown_id: t.targetUnknownId,
    conflicting_target: t.targetConflict,
    ambiguous_name: t.targetAmbiguous,
    not_found: t.targetNotFound,
  };
  return fillTemplate(templates[reason], { name });
}

export type ProjectToolOutcomeKind = "activated" | "awaiting_confirmation" | "failed";

export type ProjectToolOutcomeInput = {
  kind: ProjectToolOutcomeKind;
  name: string;
  version: number;
  trial?: TrialReport;
  trialError?: string;
};

function summarizeTrialResult(trial: TrialReport, t: ProjectToolsWords, language: Language): string {
  const formatted = formatModuleOutput(trial);
  const rows = formatted.rows
    .slice(0, 6)
    .map((r) => `${say(r.label, language)}: ${say(r.value, language)}`)
    .join(", ");
  const parts = [say(formatted.summary.trim(), language), rows].filter(Boolean);
  if (parts.length > 0) return parts.join(" — ");
  if (formatted.rawJson) {
    const compact = formatted.rawJson.replace(/\s+/g, " ").trim();
    return compact.length > 220 ? `${compact.slice(0, 217)}…` : compact;
  }
  return t.none;
}

/** Build a strictly factual chat message from the real sandbox trial outcome (never model claims). */
export function formatProjectToolOutcome(
  input: ProjectToolOutcomeInput,
  t: ProjectToolsWords,
  language: Language = "en",
): string {
  const { kind, trial } = input;
  const values = { name: input.name, v: String(input.version) };
  if (kind === "failed") {
    const stored = input.trialError?.trim() || trial?.summary.trim();
    const reason = (stored ? say(stored, language) : t.trialCodeError).replace(/[.。]+$/u, "");
    return fillTemplate(t.chatTrialFailed, { ...values, reason, hint: t.trialFixInChatHint });
  }
  const activated = kind === "activated";
  if (trial && (trial.summary.trim() || trial.rows.length > 0 || trial.rawOutput !== undefined)) {
    const template = activated ? t.chatActivated : t.chatAwaitingConfirm;
    return fillTemplate(template, { ...values, result: summarizeTrialResult(trial, t, language) });
  }
  return fillTemplate(activated ? t.chatActivatedNoResult : t.chatAwaitingConfirmNoResult, values);
}

/** The message about a version the server already holds (the same reply shown once more). */
function outcomeFromStoredVersion(
  tool: ProjectTool,
  ver: ProjectTool["versions"][number],
  t: ProjectToolsWords,
  language: Language,
): string {
  const trial = ver.lastTrial;
  // Without a trial, or turned off, rejected or replaced since: only that it was prepared is still true.
  if (!trial || (trial.passed && ver.status !== "active" && ver.status !== "tested")) {
    return fillTemplate(t.proposalChat, { name: tool.name });
  }
  const kind: ProjectToolOutcomeKind = !trial.passed
    ? "failed"
    : ver.status === "active"
      ? "activated"
      : "awaiting_confirmation";
  return formatProjectToolOutcome({ kind, name: tool.name, version: ver.version, trial }, t, language);
}

/** The message about the version this very reply already made, if the server holds one. */
function storedOutcome(
  tools: readonly ProjectTool[],
  requestId: string,
  t: ProjectToolsWords,
  language: Language,
): string | undefined {
  for (const tool of tools) {
    const ver = tool.versions.find((item) => item.requestId === requestId);
    if (ver) return outcomeFromStoredVersion(tool, ver, t, language);
  }
  return undefined;
}

const CAPTAIN_VERB =
  /(?:^|[^\p{L}\p{N}])(?:создай|создать|сделай|сделать|добавь|добавить|напиши|написать|подготовь|подготовить|собери|собрать|измени|изменить|обнови|обновить|доработай|доработать|исправь|исправить|поправь|поправить|переделай|переделать|поменяй|поменять|перепиши|переписать|замени|заменить|create|build|make|add|write|update|modify|edit|fix|change|refine|adjust|crie|criar|faca|faça|fazer|adicione|adicionar|escreva|escrever|atualize|atualizar|altere|alterar|edite|corrija|ajuste)(?:те|m)?(?:$|[^\p{L}\p{N}])/iu;
const CAPTAIN_TARGET =
  /(?:^|[^\p{L}\p{N}])(?:инструмент(?:[ауеы]|ом|ов|ам|ами|ах)?|модул(?:[ьяюеи]|ей|ем|ям|ями|ях)?|расширени(?:[еяюй]|ем|ям|ями|ях)?|дашборд(?:[ауеы]|ом|ов|ам|ами|ах)?|виджет(?:[ауеы]|ом|ов|ам|ами|ах)?|скрипт(?:[ауеы]|ом|ов|ам|ами|ах)?|панел(?:[ьияю]|ей|ью|ям|ями|ях)?|tools?|modules?|extensions?|dashboards?|widgets?|scripts?|ferramentas?|m[oó]dulos?|extens(?:[aã]o|[oõ]es)|pain(?:el|[eé]is))(?:$|[^\p{L}\p{N}])/iu;
const EDIT_VERB =
  /(?:^|[^\p{L}\p{N}])(?:измени|изменить|обнови|обновить|доработай|доработать|исправь|исправить|поправь|поправить|переделай|переделать|перепиши|переписать|поменяй|поменять|уточни|уточнить|замени|заменить|убери|убрать|добавь|добавить|update|modify|edit|fix|change|refine|adjust|rework|remove|drop|rewrite|atualize|atualizar|altere|alterar|edite|corrija|ajuste|remova)(?:те|m)?(?:$|[^\p{L}\p{N}])/iu;
const COMPETING_OBJECT =
  /(?:обзор|сводк|доск[ауеи]|план|цел[ьию]|подцел|задач|встреч|созвон|собрани|расписан|поручени|таймер|напомин|отдел|команд|сотрудник|роль|навык|board|overview|plan|goal|subgoal|task|meeting|schedule|timer|reminder|department|team|member|crew|role|skill|quadro|resumo|plano|meta|tarefa|reuni[ãa]o|agenda|temporizador|equipe|departamento|papel|habilidade)/iu;
const ANAPHORA =
  /(?:^|[^\p{L}\p{N}])(?:его|её|ее|этот|эту|него|неё|нее|it|this|ele|ela|esse|essa)(?:$|[^\p{L}\p{N}])/iu;
const CONCEPTUAL_QUESTION =
  /(?:стоит\s+ли|нужн[оаы]?\s+ли|надо\s+ли|should\s+we|do\s+we\s+need|is\s+it\s+worth|vale\s+a\s+pena|precisamos|devemos)/iu;
const NEGATION_REQUEST =
  /(?:^|[^\p{L}\p{N}])(?:не\s+(?:надо|нужн[оаы]?|стоит|создава(?:й|ть)|дела(?:й|ть)|меня(?:й|ть)|обновля(?:й|ть)|трога(?:й|ть))|без\s+модул[ьяюеи]|don['’]?t|do\s+not|never|no\s+need\s+to|n[ãa]o\s+(?:crie|fa[çc]a|altere|atualize|precisa))(?:$|[^\p{L}\p{N}])/iu;
const DISCUSSION_REQUEST =
  /(?:^|[^\p{L}\p{N}])(?:объясни(?:те)?|расскажи(?:те)?|поясни(?:те)?|опиши(?:те)?|обсуди(?:м|те)?|поговорим|подумаем|как\s+работает|как\s+создать|зачем\s+нужен|explain|describe|discuss|talk\s+about|tell\s+me\s+about|how\s+does|how\s+to|explique|descreva|discuta|fale\s+sobre|como\s+funciona|como\s+criar)(?:$|[^\p{L}\p{N}])/iu;
const POLITE_REQUEST =
  /(?:можешь|можете|сможешь|can\s+you|could\s+you|would\s+you|please|pode|poderia)/iu;

function stemWord(word: string): string {
  const len = word.length;
  if (len >= 6) return word.slice(0, len - 2);
  if (len >= 5) return word.slice(0, len - 1);
  return word;
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function mentionsExistingTool(
  text: string,
  existingTools: readonly Pick<ProjectTool, "id" | "name">[],
): boolean {
  const lower = text.toLocaleLowerCase();
  const messageWords = lower.match(/[\p{L}\p{N}_-]+/gu) ?? [];
  for (const tool of existingTools) {
    const id = tool.id.trim().toLowerCase();
    if (id.length >= 3 && id !== "tool") {
      const idRe = new RegExp(
        `(?:^|[^\\p{L}\\p{N}_-])${escapeRegExp(id)}(?:$|[^\\p{L}\\p{N}_-])`,
        "u",
      );
      if (idRe.test(lower)) return true;
    }
    const name = tool.name.trim().toLocaleLowerCase();
    if (!name) continue;
    const nameRe = new RegExp(
      `(?:^|[^\\p{L}\\p{N}])${escapeRegExp(name)}(?:$|[^\\p{L}\\p{N}])`,
      "u",
    );
    if (nameRe.test(lower)) return true;
    const words = (name.match(/[\p{L}\p{N}]+/gu) ?? []).filter((w) => w.length >= 4);
    if (
      words.length > 0 &&
      words.every((w) => {
        const stem = stemWord(w);
        return messageWords.some((mw) => mw.startsWith(stem));
      })
    ) {
      return true;
    }
  }
  return false;
}

/** Deterministically detect whether the captain's own message explicitly asked for or refined a module. */
export function isDirectCaptainModuleRequest(
  userMessage: string,
  existingTools: readonly Pick<ProjectTool, "id" | "name">[] = [],
): boolean {
  const text = userMessage.trim();
  if (!text) return false;
  if (CONCEPTUAL_QUESTION.test(text) || NEGATION_REQUEST.test(text) || DISCUSSION_REQUEST.test(text)) {
    return false;
  }
  if (text.endsWith("?") && !POLITE_REQUEST.test(text)) return false;
  if (CAPTAIN_VERB.test(text) && CAPTAIN_TARGET.test(text)) return true;
  if (!existingTools.length) return false;
  return (
    mentionsExistingTool(text, existingTools) ||
    (EDIT_VERB.test(text) && !COMPETING_OBJECT.test(text) && (ANAPHORA.test(text) || text.length <= 180))
  );
}

/** Auto-activate only direct captain requests that passed trial with no extra consent needed. */
export function shouldAutoActivateProposal(
  initiator: Initiator,
  paused: boolean,
  trialError: string | undefined,
  version: { consentRequired: boolean; lastTrial?: { passed: boolean } } | undefined,
): boolean {
  return Boolean(
    initiator === "captain" &&
      !paused &&
      !trialError &&
      version &&
      !version.consentRequired &&
      version.lastTrial?.passed === true,
  );
}

export type UseProjectToolChatOptions = {
  snapshot: SandboxSnapshot;
  owner: boolean;
  paused: boolean;
  enabled?: boolean;
  onChanged?: () => void;
};

const messageOf = (err: unknown, fallback: string) => (err instanceof Error ? err.message : fallback);

/** Store the model's module as a draft of its target. One the captain asked for is tried at once on the project's data;
 * the officer's own waits for the button: its code may send that data out. */
async function draftAndTry(
  proposal: ProjectToolProposal,
  target: Extract<ProjectToolTargetResult, { ok: true }>,
  { initiator, requestId, expected }: { initiator: Initiator; requestId: string; expected: number },
  { snapshot, failed }: { snapshot: SandboxSnapshot; failed: string },
) {
  const { name, kind, purpose, inputs, permissions, verificationHint, source } = proposal;
  const fields = { initiator, purpose, inputs, permissions, verificationHint, source, requestId };
  let { tool, revision } =
    target.operation === "version"
      ? await proposeToolVersion(target.toolId, expected, fields)
      : await createProjectTool(expected, { name, kind, ...fields });
  const version = tool.versions[tool.versions.length - 1]!.version;
  let trialError: string | undefined;
  if (initiator === "captain") {
    try {
      ({ tool, revision } = await runToolTrial(tool.id, version, revision, snapshot));
    } catch (err) {
      trialError = messageOf(err, failed);
    }
  }
  return { tool, revision, version, trialError };
}

/** Manage chat-driven sandbox module proposals, deduplication, trial execution and approval. */
export function useProjectToolChat({
  snapshot,
  owner,
  paused,
  enabled = true,
  onChanged,
}: UseProjectToolChatOptions) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const [tools, setTools] = useState<ProjectTool[]>([]);
  const [pending, setPending] = useState<PendingProjectToolProposal | null>(null);
  const [running, setRunning] = useState(0);
  const busy = running > 0;
  const seenRequests = useRef(new Map<string, string>());
  /** Modules of read replies that the server was asked about and does not hold. */
  const unsaved = useRef(new Set<string>());
  const revisionRef = useRef(0);
  const toolsRef = useRef<ProjectTool[]>([]);
  toolsRef.current = tools;

  /** An answer older than what is already known (a change was saved meanwhile) is not taken. */
  const syncLatest = useCallback(async (): Promise<{ revision: number; tools: ProjectTool[] }> => {
    const state = await fetchProjectTools();
    if (state.revision < revisionRef.current) return { revision: revisionRef.current, tools: toolsRef.current };
    setTools(state.tools);
    revisionRef.current = state.revision;
    toolsRef.current = state.tools;
    return state;
  }, []);

  const refresh = useCallback(async () => {
    if (enabled) await syncLatest().catch(() => {});
  }, [enabled, syncLatest]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const applyTool = useCallback(
    (rev: number, updated: ProjectTool) => {
      revisionRef.current = rev;
      setTools((prev) => {
        const known = prev.some((item) => item.id === updated.id);
        const next = known ? prev.map((item) => (item.id === updated.id ? updated : item)) : [...prev, updated];
        toolsRef.current = next;
        return next;
      });
      onChanged?.();
    },
    [onChanged],
  );

  const isModuleRequest = useCallback(
    (userMessage: string) => isDirectCaptainModuleRequest(userMessage, toolsRef.current),
    [],
  );

  const sanitizeAssistantMessage = useCallback(
    (raw: string) => {
      const parsed = parseProjectToolAction(raw);
      if (!parsed.matched) return raw;
      if (!parsed.ok) return besideWords(raw, t.invalidProposal);
      return besideWords(
        raw,
        storedOutcome(toolsRef.current, parsed.requestId, t, language) ??
          seenRequests.current.get(parsed.requestId) ??
          (unsaved.current.has(parsed.requestId)
            ? t.proposalUnsaved
            : fillTemplate(t.proposalChat, { name: parsed.proposal.name })),
      );
    },
    [t, language],
  );

  /** Before a chat is shown: whether the modules its replies speak of are there. Unread, nothing is claimed. */
  const checkSaved = useCallback(
    async (replies: readonly string[]) => {
      if (!enabled || !owner) return;
      const ids = replies.flatMap((raw) => {
        const parsed = parseProjectToolAction(raw);
        return parsed.matched && parsed.ok ? [parsed.requestId] : [];
      });
      const held = (tools: readonly ProjectTool[], id: string) =>
        tools.some((tool) => tool.versions.some((ver) => ver.requestId === id));
      if (ids.every((id) => held(toolsRef.current, id) || unsaved.current.has(id))) return;
      const synced = await syncLatest().catch(() => undefined);
      if (synced) for (const id of ids) if (!held(synced.tools, id)) unsaved.current.add(id);
    },
    [enabled, owner, syncLatest],
  );

  const takeReply = useCallback(
    async (raw: string, userMessage: string): Promise<{ handled: boolean; text: string }> => {
      const parsed = parseProjectToolAction(raw);
      if (!parsed.matched) return { handled: false, text: raw };
      if (!parsed.ok) return { handled: true, text: t.invalidProposal };
      const preparedText = fillTemplate(t.proposalChat, { name: parsed.proposal.name });
      if (!owner) return { handled: true, text: preparedText };
      const cached = seenRequests.current.get(parsed.requestId);
      if (cached !== undefined) return { handled: true, text: cached };
      seenRequests.current.set(parsed.requestId, preparedText);
      setRunning((n) => n + 1);
      try {
        const synced = await syncLatest();
        const stored = storedOutcome(synced.tools, parsed.requestId, t, language);
        if (stored !== undefined) {
          seenRequests.current.set(parsed.requestId, stored);
          return { handled: true, text: stored };
        }
        const initiator: Initiator = isDirectCaptainModuleRequest(userMessage, synced.tools)
          ? "captain"
          : "officer";
        const p = parsed.proposal;
        const target = resolveProjectToolTarget(p, synced.tools);
        if (!target.ok) {
          const refusalText = targetRefusalText(target.reason, p.name, t);
          seenRequests.current.set(parsed.requestId, refusalText);
          return { handled: true, text: refusalText };
        }
        const draft = await draftAndTry(
          p,
          target,
          { initiator, requestId: parsed.requestId, expected: synced.revision },
          { snapshot, failed: t.failed },
        );
        const { version, trialError } = draft;
        let { tool, revision } = draft;
        const tried = tool.versions.find((item) => item.version === version);
        const activate = shouldAutoActivateProposal(initiator, paused, trialError, tried);
        // The draft exists on the server even if its activation is then refused.
        applyTool(revision, tool);
        if (activate) {
          ({ tool, revision } = await activateToolVersion(tool.id, version, revision, false));
          applyTool(revision, tool);
        }
        const kind: ProjectToolOutcomeKind = activate
          ? "activated"
          : trialError || (tried?.lastTrial && !tried.lastTrial.passed)
            ? "failed"
            : "awaiting_confirmation";
        const trial = tool.versions.find((item) => item.version === version)?.lastTrial ?? tried?.lastTrial;
        const text =
          trial || trialError
            ? formatProjectToolOutcome({ kind, name: tool.name, version, trial, trialError }, t, language)
            : fillTemplate(t.proposalChat, { name: tool.name });
        seenRequests.current.set(parsed.requestId, text);
        setPending(activate ? null : { tool, version, initiator, error: trialError });
        return { handled: true, text };
      } catch (err) {
        seenRequests.current.delete(parsed.requestId);
        return { handled: true, text: messageOf(err, t.failed) };
      } finally {
        setRunning((n) => n - 1);
      }
    },
    [applyTool, owner, paused, snapshot, syncLatest, t, language],
  );

  const handleAssistantReply = useCallback(
    async (raw: string, userMessage: string): Promise<{ handled: boolean; text: string }> => {
      const taken = await takeReply(raw, userMessage);
      return taken.handled ? { handled: true, text: besideWords(raw, taken.text) } : taken;
    },
    [takeReply],
  );

  /**
   * One action of the proposal dialog, on the revision the server has now. Its answer or refusal belongs to the
   * proposal it was asked for: a closed window stays closed and a newer proposal stays as it is.
   */
  const onPending = useCallback(
    async (
      action: (proposal: PendingProjectToolProposal, revision: number) => Promise<PendingProjectToolProposal | null>,
    ) => {
      if (!pending) return;
      const settle = (next: PendingProjectToolProposal | null) =>
        setPending((current) => (current === pending ? next : current));
      setRunning((n) => n + 1);
      try {
        settle(await action(pending, (await syncLatest()).revision));
      } catch (err) {
        settle({ ...pending, error: messageOf(err, t.failed) });
      } finally {
        setRunning((n) => n - 1);
      }
    },
    [pending, syncLatest, t.failed],
  );

  const retryTrial = useCallback(async () => {
    if (paused) return;
    await onPending(async (p, revision) => {
      const trialed = await runToolTrial(p.tool.id, p.version, revision, snapshot);
      applyTool(trialed.revision, trialed.tool);
      return { ...p, tool: trialed.tool, error: undefined };
    });
  }, [applyTool, onPending, paused, snapshot]);

  /** Activating and rejecting both end the proposal. */
  const closePending = useCallback(
    (
      call: (proposal: PendingProjectToolProposal, revision: number) => Promise<{ revision: number; tool: ProjectTool }>,
    ) =>
      onPending(async (p, revision) => {
        const res = await call(p, revision);
        applyTool(res.revision, res.tool);
        return null;
      }),
    [applyTool, onPending],
  );

  const activatePending = useCallback(
    (consentGranted: boolean) =>
      closePending((p, revision) => activateToolVersion(p.tool.id, p.version, revision, consentGranted)),
    [closePending],
  );

  const rejectPending = useCallback(
    () => closePending((p, revision) => rejectToolVersion(p.tool.id, p.version, revision)),
    [closePending],
  );

  const promptBlock = projectToolPrompt(tools);
  const initiativePromptBlock = projectToolInitiativePrompt();
  return {
    pending,
    busy,
    promptBlock,
    initiativePromptBlock,
    isModuleRequest,
    sanitizeAssistantMessage,
    checkSaved,
    handleAssistantReply,
    retryTrial,
    activatePending,
    rejectPending,
    dismissPending: () => setPending(null),
    refresh,
  };
}
