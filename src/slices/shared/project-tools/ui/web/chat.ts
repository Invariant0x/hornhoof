import { useCallback, useEffect, useRef, useState } from "react";
import { fillTemplate, useCopy, useLocale, type Language } from "#locale";
import { answerObjects, commandOf, say } from "#api";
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
const OPTIONAL_KEYS = ["mode", "toolId", "go"];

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
  /** The captain's word, as the officer passes it on: tried and turned on at once. Without it the button does that. */
  go: boolean;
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

/** The modules the project has, for the letter; how to ask for one stands in the officer's instructions. */
export function projectToolPrompt(existingTools: readonly PromptToolRef[] = []): string {
  return existingTools.length ? `Modules: ${existingTools.slice(0, 16).map(formatToolEntry).join(", ")}.` : "";
}

/** The words an answer says before the module it ends with stay with what the chat says of the module. */
const besideWords = (raw: string, text: string) => [commandOf(raw)?.words, text].filter(Boolean).join("\n\n");

/** Strictly parse an assistant reply for a `project_tool` proposal; ordinary prose never matches. */
export function parseProjectToolAction(raw: string): ParseProjectToolResult {
  if (typeof raw !== "string" || !ACTION_RE.test(raw)) {
    return { matched: false };
  }
  const objects = answerObjects(raw.replace(/\r\n?/g, "\n"));
  const found = objects.find((o) => o.value?.action === "project_tool");
  // One that asks for a module and does not read is refused; an example among the words is not one.
  if (!found) return objects.some((o) => !o.value && ACTION_RE.test(o.text)) ? REFUSED : { matched: false };
  const body = found.text;
  const obj = found.value!;
  const keys = Object.keys(obj);
  // Any other key is refused, so a reply cannot name its own consent.
  if (
    BASE_KEYS.some((k) => !Object.hasOwn(obj, k)) ||
    keys.some((k) => !BASE_KEYS.includes(k) && !OPTIONAL_KEYS.includes(k)) ||
    (obj.go !== undefined && typeof obj.go !== "boolean")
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
      go: obj.go === true,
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

/** Turned on at once: only by the captain's word, after a passed trial, with no extra consent needed. */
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
    async (raw: string): Promise<{ handled: boolean; text: string }> => {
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
        const p = parsed.proposal;
        const initiator: Initiator = p.go ? "captain" : "officer";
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
    async (raw: string): Promise<{ handled: boolean; text: string }> => {
      const taken = await takeReply(raw);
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
  return {
    pending,
    busy,
    promptBlock,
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
