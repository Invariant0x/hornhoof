import { useCallback, useEffect, useRef, useState } from "react";
import { useCopy, useLocale, type Language } from "#locale";
import { balancedObjects } from "#api";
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
import { formatSources } from "./labels";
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
const FORBIDDEN_MARKERS = [
  "secret",
  "vault",
  "credential",
  "token",
  "other_project",
  "other-project",
  "cross_project",
  "shell",
  "exec",
  "network",
  "http",
  "fs:",
  "env",
];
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
const FORBIDDEN_KEYS = new Set(["consentGranted", "approved", "initiator", "autoActivate"]);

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
  | { matched: true; ok: false; error: string };

export type PendingProjectToolProposal = {
  tool: ProjectTool;
  version: number;
  initiator: Initiator;
  answer: string;
  trialError?: string;
};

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
    if (/"action"\s*:\s*"project_tool"/.test(text)) return text;
  }
  return undefined;
}

function extractJsonBody(raw: string): string | undefined {
  const trimmed = raw.trim();
  const fences = [...trimmed.matchAll(/\x60{3}(?:json)?[ \t]*(?:\r?\n|\s)([\s\S]*?)\r?\n?[ \t]*\x60{3}/gi)];
  if (fences.length === 1) {
    const inner = fences[0]![1]!.trim();
    if (/"action"\s*:\s*"project_tool"/.test(inner)) return inner;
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

function cleanAllowlist(
  value: unknown,
  allowed: ReadonlySet<string>,
  allowEmpty = false,
): string[] | undefined {
  if (!Array.isArray(value) || (!allowEmpty && value.length === 0)) return undefined;
  const seen = new Set<string>();
  for (const item of value) {
    if (typeof item !== "string") return undefined;
    const norm = item.trim().toLowerCase();
    if (!norm) continue;
    if (FORBIDDEN_MARKERS.some((m) => norm.includes(m)) || !allowed.has(norm)) return undefined;
    seen.add(norm);
  }
  if (!allowEmpty && seen.size === 0) return undefined;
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
export function projectToolInitiativePrompt(language: Language): string {
  if (language === "ru") {
    return "При необходимости предложи модуль одним JSON-объектом с полями action=project_tool, name, kind=dashboard, purpose, inputs[], permissions[], verificationHint, source (JS с return), answer. До включения нужно согласие капитана; иначе обычный текст.";
  }
  if (language === "pt-BR") {
    return "Se precisar, proponha um módulo em um objeto JSON com campos action=project_tool, name, kind=dashboard, purpose, inputs[], permissions[], verificationHint, source (JS com return), answer. Exige aprovação do capitão antes de ativar; senão texto simples.";
  }
  return "When needed, propose a module as one JSON object with fields action=project_tool, name, kind=dashboard, purpose, inputs[], permissions[], verificationHint, source (JS with return), answer. Captain approval is required before activation; else plain text.";
}

/** Compact prompt block for the first officer describing optional sandboxed JS modules. */
export function projectToolPrompt(
  language: Language,
  existingTools: readonly PromptToolRef[] = [],
): string {
  const existing = existingTools.length
    ? existingTools
        .slice(0, 16)
        .map(formatToolEntry)
        .join(", ")
    : language === "ru"
      ? "нет"
      : language === "pt-BR"
        ? "nenhuma"
        : "none";

  if (language === "ru") {
    return [
      "JS-модуль. Иначе текст; для кода ТОЛЬКО JSON:",
      '{"action":"project_tool","name":"Сводка","kind":"dashboard","purpose":"Данные","inputs":["web"],"permissions":["web:read"],"verificationHint":"Сверить","source":"const data = await web.json(\'https://example.invalid/data.json\'); return { summary: String(data.title), rows: [{ label: \'Value\', value: data.value }] };","answer":"Черновик модуля подготовлен для проверки."}',
      "web.json/web.text дают значение сразу (await ок, .then() нельзя). Для правки укажи точное name и новый source (без дубля и ID/mode).",
      "kind: tool,extension,dashboard. inputs: goals,subgoals,tasks,results,web([]). perms: read:goals,read:subgoals,read:tasks,read:results,render:summary,web:read,export:local-report.",
      `Модули: ${existing}.`,
    ].join("\n");
  }
  if (language === "pt-BR") {
    return [
      "Módulo JS. Se texto bastar, responda texto. Senão SÓ JSON:",
      '{"action":"project_tool","name":"Resumo","kind":"dashboard","purpose":"Dados","inputs":["web"],"permissions":["web:read"],"verificationHint":"Conferir","source":"const data = await web.json(\'https://example.invalid/data.json\'); return { summary: String(data.title), rows: [{ label: \'Value\', value: data.value }] };","answer":"Rascunho do módulo preparado para teste."}',
      "web.json/web.text retornam direto (await ok, sem .then()). Para editar, use o name exato e novo source (sem duplicar nem ID/mode).",
      "kind: tool,extension,dashboard. inputs: goals,subgoals,tasks,results,web([]). perms: read:goals,read:subgoals,read:tasks,read:results,render:summary,web:read,export:local-report.",
      `Módulos: ${existing}.`,
    ].join("\n");
  }
  return [
    "JS module. If text suffices, reply text. Else ONLY JSON:",
    '{"action":"project_tool","name":"Digest","kind":"dashboard","purpose":"Data","inputs":["web"],"permissions":["web:read"],"verificationHint":"Check","source":"const data = await web.json(\'https://example.invalid/data.json\'); return { summary: String(data.title), rows: [{ label: \'Value\', value: data.value }] };","answer":"Module draft prepared for testing."}',
    "web.json/web.text return data directly (await ok, no .then()). To update, send exact name and new source (no duplicate, ID or mode).",
    "kind: tool,extension,dashboard. inputs: goals,subgoals,tasks,results,web([]). perms: read:goals,read:subgoals,read:tasks,read:results,render:summary,web:read,export:local-report.",
    `Modules: ${existing}.`,
  ].join("\n");
}

/** Strictly parse an assistant reply for a `project_tool` proposal; ordinary prose never matches. */
export function parseProjectToolAction(raw: string): ParseProjectToolResult {
  if (typeof raw !== "string" || !/"action"\s*:\s*"project_tool"/.test(raw)) {
    return { matched: false };
  }
  const body = extractJsonBody(raw);
  if (!body) return { matched: true, ok: false, error: "format" };
  let parsed: unknown;
  try {
    parsed = JSON.parse(body);
  } catch {
    return { matched: true, ok: false, error: "format" };
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { matched: true, ok: false, error: "structure" };
  }
  const obj = parsed as Record<string, unknown>;
  const keys = Object.keys(obj);
  if (keys.some((k) => FORBIDDEN_KEYS.has(k))) {
    return { matched: true, ok: false, error: "forbidden_field" };
  }
  if (
    BASE_KEYS.some((k) => !Object.hasOwn(obj, k)) ||
    keys.some((k) => !BASE_KEYS.includes(k) && !OPTIONAL_KEYS.includes(k))
  ) {
    return { matched: true, ok: false, error: "structure" };
  }
  if (obj.action !== "project_tool") return { matched: false };
  let mode: ProjectToolProposal["mode"];
  if (obj.mode !== undefined) {
    if (obj.mode !== "create" && obj.mode !== "version" && obj.mode !== "update") {
      return { matched: true, ok: false, error: "mode" };
    }
    mode = obj.mode;
  }
  let toolId: string | undefined;
  if (obj.toolId !== undefined) {
    toolId = cleanString(obj, "toolId", 64, false);
    if (!toolId) {
      return { matched: true, ok: false, error: "tool_id" };
    }
  }
  const name = cleanString(obj, "name", 80, false);
  const purpose = cleanString(obj, "purpose", 400, true);
  const verificationHint = cleanString(obj, "verificationHint", 300, true);
  const answer = cleanString(obj, "answer", 1200, true);
  const kind = typeof obj.kind === "string" && ALLOWED_KINDS.has(obj.kind as ToolKind) ? (obj.kind as ToolKind) : undefined;
  const inputs = cleanAllowlist(obj.inputs, ALLOWED_SOURCES, true);
  const rawPermissions = cleanAllowlist(obj.permissions, ALLOWED_PERMISSIONS, true);
  const permissions = rawPermissions
    ? rawPermissions.includes("web:read")
      ? rawPermissions
      : [...rawPermissions, "web:read"]
    : undefined;
  const source = typeof obj.source === "string" && obj.source.trim().length > 0 ? obj.source : undefined;

  if (!name || !purpose || !verificationHint || !answer || !kind || !inputs || !permissions || !source) {
    return { matched: true, ok: false, error: "invalid_fields" };
  }
  if (utf8Bytes(source) > MAX_SOURCE_BYTES) {
    return { matched: true, ok: false, error: "source_too_large" };
  }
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
  switch (reason) {
    case "unknown_id":
      return fillTemplate(t.targetUnknownId, { name });
    case "conflicting_target":
      return fillTemplate(t.targetConflict, { name });
    case "ambiguous_name":
      return fillTemplate(t.targetAmbiguous, { name });
    case "not_found":
      return fillTemplate(t.targetNotFound, { name });
  }
}

/** Replace raw or broken `project_tool` service JSON with safe human-readable chat text. */
export function displayProjectToolMessage(raw: string, invalidFallback: string): string {
  const parsed = parseProjectToolAction(raw);
  if (!parsed.matched) return raw;
  return parsed.ok ? parsed.proposal.answer : invalidFallback;
}

export type ProjectToolOutcomeKind = "activated" | "awaiting_confirmation" | "failed" | "paused";

export type ProjectToolOutcomeInput = {
  kind: ProjectToolOutcomeKind;
  name: string;
  version: number;
  trial?: TrialReport;
  trialError?: string;
};

function fillTemplate(template: string, values: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => values[key] ?? "");
}

function summarizeTrialResult(trial: TrialReport | undefined, t: ProjectToolsWords): string {
  if (!trial) return "";
  const formatted = formatModuleOutput(trial);
  const parts: string[] = [];
  const summary = formatted.summary.trim();
  if (summary) parts.push(summary);
  if (formatted.rows.length > 0) {
    const rowText = formatted.rows
      .slice(0, 6)
      .map((r) => `${r.label}: ${r.value}`)
      .join(", ");
    if (rowText) parts.push(rowText);
  }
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
): string {
  const version = String(input.version);
  if (input.kind === "paused") {
    return fillTemplate(t.chatSavedPaused, { name: input.name, v: version });
  }
  if (input.kind === "failed") {
    const blocked = input.trial?.blockedSources ?? [];
    if (blocked.length > 0) {
      return fillTemplate(t.chatTrialBlocked, {
        name: input.name,
        v: version,
        sources: formatSources(blocked, t),
        hint: t.trialFixInChatHint,
      });
    }
    const reason = (
      input.trialError?.trim() ||
      input.trial?.summary.trim() ||
      t.trialCodeError
    ).replace(/[.。]+$/u, "");
    return fillTemplate(t.chatTrialFailed, {
      name: input.name,
      v: version,
      reason,
      hint: t.trialFixInChatHint,
    });
  }
  const hasOutput = Boolean(
    input.trial &&
      (input.trial.summary.trim() ||
        input.trial.rows.length > 0 ||
        input.trial.rawOutput !== undefined),
  );
  if (input.kind === "activated") {
    return hasOutput
      ? fillTemplate(t.chatActivated, {
          name: input.name,
          v: version,
          result: summarizeTrialResult(input.trial, t),
        })
      : fillTemplate(t.chatActivatedNoResult, { name: input.name, v: version });
  }
  return hasOutput
    ? fillTemplate(t.chatAwaitingConfirm, {
        name: input.name,
        v: version,
        result: summarizeTrialResult(input.trial, t),
      })
    : fillTemplate(t.chatAwaitingConfirmNoResult, { name: input.name, v: version });
}

function outcomeFromStoredVersion(
  tool: ProjectTool,
  ver: ProjectTool["versions"][number],
  t: ProjectToolsWords,
): string {
  if (ver.lastTrial && !ver.lastTrial.passed) {
    return formatProjectToolOutcome(
      { kind: "failed", name: tool.name, version: ver.version, trial: ver.lastTrial },
      t,
    );
  }
  if (!ver.lastTrial) {
    return formatProjectToolOutcome(
      { kind: "paused", name: tool.name, version: ver.version },
      t,
    );
  }
  if (ver.status === "active") {
    return formatProjectToolOutcome(
      { kind: "activated", name: tool.name, version: ver.version, trial: ver.lastTrial },
      t,
    );
  }
  return formatProjectToolOutcome(
    { kind: "awaiting_confirmation", name: tool.name, version: ver.version, trial: ver.lastTrial },
    t,
  );
}

const CAPTAIN_VERB =
  /(?:создай|создать|сделай|сделать|добавь|добавить|напиши|написать|подготовь|подготовить|собери|собрать|измени|изменить|обнови|обновить|доработай|доработать|исправь|исправить|поправь|поправить|переделай|переделать|поменяй|поменять|перепиши|переписать|замени|заменить|create|build|make|add|write|update|modify|edit|fix|change|refine|adjust|crie|criar|faca|faça|fazer|adicione|adicionar|escreva|escrever|atualize|atualizar|altere|alterar|edite|corrija|ajuste)/iu;
const CAPTAIN_TARGET =
  /(?:инструмент|модул[ьяюеи]|расширени[еяюй]|дашборд|виджет|скрипт|панел[ьия]|tool|module|extension|dashboard|widget|script|ferramenta|modulo|módulo|extensao|extensão|painel)/iu;
const EDIT_VERB =
  /(?:измени|изменить|обнови|обновить|доработай|доработать|исправь|исправить|поправь|поправить|переделай|переделать|перепиши|переписать|поменяй|поменять|уточни|уточнить|замени|заменить|убери|убрать|добавь|добавить|update|modify|edit|fix|change|refine|adjust|rework|remove|drop|rewrite|atualize|atualizar|altere|alterar|edite|corrija|ajuste|remova)/iu;
const COMPETING_OBJECT =
  /(?:обзор|доск[ауеи]|план|цел[ьию]|подцел|задач|встреч|созвон|собрани|расписан|таймер|напомин|отдел|команд|сотрудник|роль|навык|board|overview|plan|goal|subgoal|task|meeting|schedule|timer|reminder|department|team|member|crew|role|skill|quadro|resumo|plano|meta|tarefa|reuni[ãa]o|agenda|temporizador|equipe|departamento|papel|habilidade)/iu;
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
    if (lower.includes(name)) return true;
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
  if (mentionsExistingTool(text, existingTools)) return true;
  if (
    EDIT_VERB.test(text) &&
    !COMPETING_OBJECT.test(text) &&
    (ANAPHORA.test(text) || text.length <= 180)
  ) {
    return true;
  }
  return false;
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
  const [revision, setRevision] = useState(0);
  const [pending, setPending] = useState<PendingProjectToolProposal | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const seenRequests = useRef(new Map<string, string>());
  const revisionRef = useRef(0);
  revisionRef.current = revision;
  const toolsRef = useRef<ProjectTool[]>([]);
  toolsRef.current = tools;

  const syncLatest = useCallback(async (): Promise<{ revision: number; tools: ProjectTool[] }> => {
    try {
      const state = await fetchProjectTools();
      setRevision(state.revision);
      setTools(state.tools);
      revisionRef.current = state.revision;
      toolsRef.current = state.tools;
      return { revision: state.revision, tools: state.tools };
    } catch {
      return { revision: revisionRef.current, tools: toolsRef.current };
    }
  }, []);

  const refresh = useCallback(async () => {
    if (!enabled) return;
    await syncLatest();
  }, [enabled, syncLatest]);

  useEffect(() => {
    if (!enabled) return;
    void refresh();
  }, [enabled, refresh]);

  const applyTool = useCallback(
    (rev: number, updated: ProjectTool) => {
      revisionRef.current = rev;
      setRevision(rev);
      setTools((prev) => {
        const next = prev.some((item) => item.id === updated.id)
          ? prev.map((item) => (item.id === updated.id ? updated : item))
          : [...prev, updated];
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
      if (!parsed.ok) return t.invalidProposal;
      for (const tool of toolsRef.current) {
        const ver = tool.versions.find((item) => item.requestId === parsed.requestId);
        if (ver) return outcomeFromStoredVersion(tool, ver, t);
      }
      return fillTemplate(t.proposalSavedChat, { name: parsed.proposal.name });
    },
    [t],
  );

  const handleAssistantReply = useCallback(
    async (raw: string, userMessage: string): Promise<{ handled: boolean; text: string }> => {
      const parsed = parseProjectToolAction(raw);
      if (!parsed.matched) return { handled: false, text: raw };
      if (!parsed.ok) {
        setError(t.invalidProposal);
        return { handled: true, text: t.invalidProposal };
      }
      if (!owner) {
        return {
          handled: true,
          text: fillTemplate(t.proposalSavedChat, { name: parsed.proposal.name }),
        };
      }
      const cached = seenRequests.current.get(parsed.requestId);
      if (cached !== undefined) {
        return { handled: true, text: cached };
      }
      const inflightText = fillTemplate(t.proposalSavedChat, { name: parsed.proposal.name });
      seenRequests.current.set(parsed.requestId, inflightText);
      setBusy(true);
      setError("");
      try {
        const synced = await syncLatest();
        const initiator: Initiator = isDirectCaptainModuleRequest(userMessage, synced.tools)
          ? "captain"
          : "officer";
        const p = parsed.proposal;
        const target = resolveProjectToolTarget(p, synced.tools);
        if (!target.ok) {
          const refusalText = targetRefusalText(target.reason, p.name, t);
          seenRequests.current.set(parsed.requestId, refusalText);
          setError(refusalText);
          return { handled: true, text: refusalText };
        }
        const created =
          target.operation === "version"
            ? await proposeToolVersion(target.toolId, synced.revision, {
                initiator,
                purpose: p.purpose,
                inputs: p.inputs,
                permissions: p.permissions,
                verificationHint: p.verificationHint,
                source: p.source,
                requestId: parsed.requestId,
              })
            : await createProjectTool(synced.revision, {
                name: p.name,
                kind: p.kind,
                initiator,
                purpose: p.purpose,
                inputs: p.inputs,
                permissions: p.permissions,
                verificationHint: p.verificationHint,
                source: p.source,
                requestId: parsed.requestId,
              });
        let latestTool = created.tool;
        let latestRev = created.revision;
        const ver = latestTool.versions[latestTool.versions.length - 1]!.version;
        let trialError: string | undefined;
        if (!paused) {
          try {
            const trialed = await runToolTrial(latestTool.id, ver, latestRev, snapshot);
            latestTool = trialed.tool;
            latestRev = trialed.revision;
          } catch (err) {
            trialError = err instanceof Error ? err.message : t.failed;
          }
        }
        const createdVer = latestTool.versions.find((item) => item.version === ver);
        if (shouldAutoActivateProposal(initiator, paused, trialError, createdVer)) {
          const activated = await activateToolVersion(latestTool.id, ver, latestRev, false);
          applyTool(activated.revision, activated.tool);
          setPending(null);
          const activatedVer = activated.tool.versions.find((item) => item.version === ver);
          const outcomeText = formatProjectToolOutcome(
            {
              kind: "activated",
              name: activated.tool.name,
              version: ver,
              trial: activatedVer?.lastTrial ?? createdVer?.lastTrial,
            },
            t,
          );
          seenRequests.current.set(parsed.requestId, outcomeText);
          return { handled: true, text: outcomeText };
        }
        applyTool(latestRev, latestTool);
        const outcomeKind: ProjectToolOutcomeKind =
          paused && !createdVer?.lastTrial
            ? "paused"
            : trialError || (createdVer?.lastTrial && !createdVer.lastTrial.passed)
              ? "failed"
              : "awaiting_confirmation";
        const outcomeText = formatProjectToolOutcome(
          {
            kind: outcomeKind,
            name: latestTool.name,
            version: ver,
            trial: createdVer?.lastTrial,
            trialError,
          },
          t,
        );
        seenRequests.current.set(parsed.requestId, outcomeText);
        setPending({ tool: latestTool, version: ver, initiator, answer: outcomeText, trialError });
        return { handled: true, text: outcomeText };
      } catch (err) {
        seenRequests.current.delete(parsed.requestId);
        const msg = err instanceof Error ? err.message : t.failed;
        setError(msg);
        return { handled: true, text: msg };
      } finally {
        setBusy(false);
      }
    },
    [applyTool, owner, paused, snapshot, syncLatest, t],
  );

  const retryTrial = useCallback(async () => {
    if (!pending || paused) return;
    setBusy(true);
    setError("");
    try {
      const synced = await syncLatest();
      const trialed = await runToolTrial(pending.tool.id, pending.version, synced.revision, snapshot);
      applyTool(trialed.revision, trialed.tool);
      setPending({ ...pending, tool: trialed.tool, trialError: undefined });
    } catch (err) {
      const msg = err instanceof Error ? err.message : t.failed;
      setPending({ ...pending, trialError: msg });
    } finally {
      setBusy(false);
    }
  }, [applyTool, paused, pending, snapshot, syncLatest, t.failed]);

  const activatePending = useCallback(
    async (consentGranted: boolean) => {
      if (!pending) return;
      setBusy(true);
      setError("");
      try {
        const synced = await syncLatest();
        const res = await activateToolVersion(
          pending.tool.id,
          pending.version,
          synced.revision,
          consentGranted,
        );
        applyTool(res.revision, res.tool);
        setPending(null);
      } catch (err) {
        setError(err instanceof Error ? err.message : t.failed);
      } finally {
        setBusy(false);
      }
    },
    [applyTool, pending, syncLatest, t.failed],
  );

  const rejectPending = useCallback(
    async (reason?: string) => {
      if (!pending) return;
      setBusy(true);
      setError("");
      try {
        const synced = await syncLatest();
        const res = await rejectToolVersion(
          pending.tool.id,
          pending.version,
          synced.revision,
          reason,
        );
        applyTool(res.revision, res.tool);
        setPending(null);
      } catch (err) {
        setError(err instanceof Error ? err.message : t.failed);
      } finally {
        setBusy(false);
      }
    },
    [applyTool, pending, syncLatest, t.failed],
  );

  const promptBlock = projectToolPrompt(language, tools);
  const initiativePromptBlock = projectToolInitiativePrompt(language);
  return {
    tools,
    revision,
    pending,
    busy,
    error,
    promptBlock,
    initiativePromptBlock,
    isModuleRequest,
    sanitizeAssistantMessage,
    handleAssistantReply,
    retryTrial,
    activatePending,
    rejectPending,
    dismissPending: () => setPending(null),
    refresh,
  };
}
