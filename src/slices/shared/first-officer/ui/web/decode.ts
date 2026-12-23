import { balancedObjects } from "#api";
import { parseDifficulty } from "./difficulty";
import { cleanRoleLabel, fold, isReservedSkillId } from "./roles";

export { fold, parseDifficulty };

export type Edit = { title: string; reason: string; message?: string };
/** F54→F55: a department proposed with the plan. `tasks` and `lead` are 1-based numbers of the plan's tasks in the order
 * they are written across all branches; local code turns them into ids. */
export type PlanDepartmentDraft = { name: string; purpose: string; lead?: number; tasks: number[] };
export type Plan = {
  title: string;
  result: string;
  message?: string;
  departments?: PlanDepartmentDraft[];
  /** F54 S1-A: numbers of tasks that need no other task's result and can start at once, counted as for departments. */
  now?: number[];
  branches: {
    title: string;
    reason: string;
    tasks: {
      title: string;
      detail: string;
      role: string;
      skills: string[];
      difficulty?: number;
      criteria?: string;
      /** F06 P4: the catalog profile (area of work) the task's role needs; the crew keeps only ids its catalog has.
       * Named `area`, not `profile`: `profile` stays refused, the model never names a subscription profile. */
      area?: string;
    }[];
  }[];
};

export type ProposalIssue =
  | "format"
  | "structure"
  | "branch-count"
  | "unsafe";

export class ProposalError extends Error {
  readonly issue: ProposalIssue;
  constructor(issue: ProposalIssue) {
    super("Invalid proposal");
    this.name = "ProposalError";
    this.issue = issue;
  }
}

export function issueOf(error: unknown): ProposalIssue | undefined {
  return error instanceof ProposalError ? error.issue : undefined;
}

// Nothing the captain writes is checked. Of the officer's text on the card only a real key is masked, by its
// known form, and the signs that would turn a line around or hide in it are dropped.
const key = /(?<![\w-])(?:sk-|ghp_|github_pat_|xox[baprs]-)[\w-]{10,}/g;
const hidden = /[^\P{Cc}\t\n]|[\u061c\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff\p{Cs}]/gu;

function bad(issue: ProposalIssue = "format"): never {
  throw new ProposalError(issue);
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v && typeof v === "object" && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype);
}

// Accept display text only. No action, identity, status or URL supplied by
// the model can be attached to a task or role.
function obj(v: unknown, keys: string[]): Record<string, unknown> {
  if (!isPlainObject(v)) bad("structure");
  // Other keys are never read: nothing but display text reaches a task or a role.
  if (keys.some((k) => !Object.hasOwn(v, k))) bad("structure");
  return v;
}

// Whatever can be kept is taken: a key is masked, markup and signs out of place are dropped, a long text is cut.
function text(v: unknown, max: number, multiline = false) {
  if (typeof v !== "string") bad("structure");
  let s = v.normalize("NFC").replace(key, "…").replace(/[<>\x60]/g, "").replace(hidden, "");
  if (!multiline) s = s.replace(/[\n\t]+/g, " ");
  s = s.trim();
  if (!s) bad("structure");
  return [...s].slice(0, max).join("").trim();
}

function arr(v: unknown, min = 0): unknown[] {
  if (!Array.isArray(v) || v.length < min) bad("structure");
  return v;
}

// Remove harmless trailing commas and NBSP outside string literals so minor
// small-model JSON punctuation slips do not discard an otherwise complete proposal.
function repairJsonSyntax(input: string): string {
  let out = "";
  let inString = false;
  let escaped = false;
  for (let i = 0; i < input.length; i++) {
    const ch = input[i]!;
    if (inString) {
      out += ch;
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === '"') {
        inString = false;
      }
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ch;
      continue;
    }
    if (ch === "\u00a0") {
      out += " ";
      continue;
    }
    if (ch === ",") {
      let j = i + 1;
      while (j < input.length && /[\s\u00a0]/.test(input[j]!)) j++;
      if (input[j] === "}" || input[j] === "]") continue;
    }
    out += ch;
  }
  return out;
}

function parse(raw: string) {
  if (typeof raw !== "string") bad("format");
  const source = raw.trim();
  const fence = /^\x60{3}(?:json)?[ \t]*(?:\r?\n|\s)([\s\S]*?)\r?\n?[ \t]*\x60{3}$/i.exec(source);
  const body = (fence ? fence[1]! : source).trim();
  if (!body) bad("format");
  try {
    return JSON.parse(body) as unknown;
  } catch {
    try {
      return JSON.parse(repairJsonSyntax(body)) as unknown;
    } catch {
      bad("format");
    }
  }
}

function unwrap(data: unknown, wrappers: string[]): unknown {
  if (!wrappers.length || !isPlainObject(data)) return data;
  const keys = Object.keys(data);
  const wrapper = wrappers.find((w) => Object.hasOwn(data, w));
  if (!wrapper) return data;
  const allowed = keys.length === 1 || (keys.length === 2 && Object.hasOwn(data, "message"));
  if (!allowed) return data;
  const inner = data[wrapper];
  if (!isPlainObject(inner)) bad("structure");
  if (Object.hasOwn(data, "message")) {
    if (Object.hasOwn(inner, "message")) bad("structure");
    return { ...inner, message: data.message };
  }
  return inner;
}

function envelope(raw: string, keys: string[], wrappers: string[] = []) {
  return obj(unwrap(parse(raw), wrappers), keys);
}

function speech(record: Record<string, unknown>) {
  return typeof record.message === "string" && record.message.trim() ? { message: text(record.message, 700, true) } : {};
}

export function decodeEdit(raw: string): Edit {
  const edit = envelope(raw, ["title", "reason"], ["edit", "subgoal"]);
  return { title: text(edit.title, 140), reason: text(edit.reason, 360, true), ...speech(edit) };
}

// The model's taste is taken as it is; only what cannot be kept is left out.
function decodeSkills(value: unknown): string[] {
  const list = Array.isArray(value) ? value : typeof value === "string" && value.trim() ? [value] : [];
  const skills = new Map<string, string>();
  for (const item of list) {
    if (typeof item !== "string" || !item.trim()) continue;
    const raw = text(item, 48);
    const clean = raw.replace(/_+/g, " ").trim();
    // A reserved name would hand the newcomer a right of the ship.
    if (clean && !isReservedSkillId(raw) && !isReservedSkillId(clean)) skills.set(fold(clean), clean);
  }
  return [...skills.values()];
}

// The numbers of this plan's tasks named in `value`, 1-based, each once.
function taskNumbers(value: unknown, count: number): number[] {
  const numbers = (Array.isArray(value) ? value : [value]).map((ref) => Number(typeof ref === "string" && !ref.trim() ? NaN : ref));
  return [...new Set(numbers.filter((n) => Number.isInteger(n) && n >= 1 && n <= count))];
}

// A department without a name or tasks of its own is left out; a task stays in the first one naming it.
function decodeDepartments(value: unknown, count: number): PlanDepartmentDraft[] | undefined {
  if (!Array.isArray(value)) return;
  const used = new Set<number>();
  const names = new Set<string>();
  const departments: PlanDepartmentDraft[] = [];
  for (const item of value) {
    if (!isPlainObject(item) || typeof item.name !== "string" || !item.name.trim()) continue;
    const tasks = taskNumbers(item.tasks, count).filter((n) => !used.has(n));
    const name = text(item.name, 80);
    if (!tasks.length || names.has(fold(name))) continue;
    names.add(fold(name));
    for (const n of tasks) used.add(n);
    const lead = taskNumbers(item.lead, count).find((n) => tasks.includes(n));
    departments.push({
      name,
      purpose: typeof item.purpose === "string" && item.purpose.trim() ? text(item.purpose, 400, true) : name,
      ...(lead !== undefined ? { lead } : {}),
      tasks,
    });
  }
  return departments.length ? departments : undefined;
}

export function decodePlan(raw: string): Plan {
  const plan = envelope(raw, ["title", "result", "branches"], ["plan", "proposal"]);
  const branches = arr(plan.branches, 1).map((b) => {
    const branch = obj(b, ["title", "reason", "tasks"]);
    const tasks = arr(branch.tasks, 1).map((t) => {
      const task = obj(t, ["title", "detail", "role"]);
      const difficulty = parseDifficulty(task.difficulty);
      const criteria = typeof task.criteria === "string" && task.criteria.trim() ? text(task.criteria, 300, true) : undefined;
      const skills = decodeSkills(task.skills);
      const rawRole = text(task.role, 64);
      const role = cleanRoleLabel(rawRole) || rawRole;
      // Optional and never fatal: only an id-shaped value is kept.
      const area = typeof task.area === "string" ? task.area.trim().toLowerCase() : "";
      return {
        title: text(task.title, 140),
        detail: text(task.detail, 500, true),
        role,
        skills,
        ...(difficulty !== undefined ? { difficulty } : {}),
        ...(criteria !== undefined ? { criteria } : {}),
        ...(/^[a-z0-9][a-z0-9-]{0,39}$/.test(area) ? { area } : {}),
      };
    });
    return { title: text(branch.title, 140), reason: text(branch.reason, 360, true), tasks };
  });
  const tasks = branches.flatMap((branch) => branch.tasks);
  const departments = decodeDepartments(plan.departments, tasks.length);
  const now = plan.now === undefined ? [] : taskNumbers(plan.now, tasks.length);
  return {
    title: text(plan.title, 140),
    result: text(plan.result, 700, true),
    branches,
    ...(departments ? { departments } : {}),
    ...(now.length ? { now } : {}),
    ...speech(plan),
  };
}

const analysis = /<\|[^|\r\n]{1,64}\|>|<\/?(?:think|thinking|analysis|reasoning|thought)\b[^>]*>/iu;
const jsonLike = /^(?:(?:\[|\{)|\x60{3}(?:json\b|\s*(?:\[|\{)))/i;
const CHAT_WRAPPER_KEYS = new Set(["message", "reply", "text", "answer", "response"]);

function validSafeMessage(value: unknown): string | undefined {
  if (typeof value !== "string") return;
  const message = value.replace(/\r\n?/g, "\n").trim();
  if (!message || analysis.test(message) || jsonLike.test(message)) return;
  return message;
}

function extractMessage(answer: string, strictKeys: boolean): string | undefined {
  let data: unknown;
  try {
    data = parse(answer);
  } catch {
    return;
  }
  if (!isPlainObject(data)) return;
  const keys = Object.keys(data);
  if (strictKeys) {
    if (keys.length !== 1 || !CHAT_WRAPPER_KEYS.has(keys[0]!)) return;
    return validSafeMessage(data[keys[0]!]);
  }
  if (Object.hasOwn(data, "message")) {
    return validSafeMessage(data.message);
  }
  if (keys.length === 1 && CHAT_WRAPPER_KEYS.has(keys[0]!)) {
    return validSafeMessage(data[keys[0]!]);
  }
  return;
}

// Ordinary conversation accepts plain display text. If a model insists on
// returning a JSON wrapper, only its own safe message field is used — never
// analysis tokens, schema fields or unvalidated proposals.
export function decodeChat(raw: string): string {
  if (typeof raw !== "string") bad("format");
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) bad("format");
  if (!jsonLike.test(answer)) {
    if (analysis.test(answer)) bad("unsafe");
    return answer;
  }
  const message = extractMessage(answer, false);
  if (!message) bad("format");
  return message;
}

export function decodeMessageWrapper(raw: string): string | undefined {
  if (typeof raw !== "string") return;
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) return;
  if (jsonLike.test(answer)) return extractMessage(answer, true);
  try {
    const fenced = extractSingleFencedJson(answer);
    if (fenced) return extractMessage(fenced, true);
  } catch {
    return;
  }
  return;
}

// Find a single balanced root JSON object when a small model prepends or appends
// a short polite sentence around a complete proposal without code fences.
function extractSingleRootObject(answer: string): string | undefined {
  const root = balancedObjects(answer).next();
  if (root.done) return;
  const { start, end, text: candidate } = root.value;
  const before = answer.slice(0, start).trim();
  const after = answer.slice(end).trim();
  const outside = [before, after].filter(Boolean).join(" ");
  if (!outside) return;
  // Never scan long prose or prose with multiple brace blocks.
  if ([...outside].length > 240 || /[{}[\]\x60]/.test(outside) || analysis.test(outside)) {
    return;
  }
  if (!/"(?:branches|title|plan|proposal|edit|subgoal)"\s*:/i.test(candidate)) return;
  return candidate;
}

// Extract a single explicit fenced JSON block when a small model adds short
// polite prose around ```json ... ``` during Prepare Plan. Never scan plain
// prose for ad-hoc JSON fragments.
function extractSingleFencedJson(answer: string): string | undefined {
  if (!answer.includes("\x60\x60\x60")) return;
  const matches = [...answer.matchAll(/\x60{3}([^\r\n\x60]*)[ \t]*(?:\r?\n|\s)([\s\S]*?)\x60{3}/g)];
  if (matches.length !== 1) bad("format");
  const match = matches[0]!;
  const tag = match[1]!.trim().toLowerCase();
  const inner = match[2]!.trim();
  const isJsonFence = tag === "json" || ((tag === "" || tag === "javascript") && (inner.startsWith("{") || inner.startsWith("[")));
  if (!isJsonFence) return;
  const outside = (answer.slice(0, match.index) + answer.slice(match.index! + match[0].length)).trim();
  if (outside && (/[{}\x60]/.test(outside) || analysis.test(outside))) {
    bad("format");
  }
  return inner;
}

function decodeStructured(source: string, kind: "main" | "child" | "edit") {
  if (kind === "edit") {
    const edit = decodeEdit(source);
    return { kind: "edit", message: edit.message ?? edit.title, edit } as const;
  }
  const plan = decodePlan(source);
  if (kind === "child" && plan.branches.length !== 1) bad("branch-count");
  // A subgoal has no departments and no marks of its own.
  if (kind === "child") {
    delete plan.departments;
    delete plan.now;
  }
  return { kind: "plan", message: plan.message ?? plan.title, plan } as const;
}

// Only a complete response in the proposal format may open Review.
// Never scan ordinary prose for fragments that happen to resemble tasks.
export function decodeReply(raw: string, kind: "main" | "child" | "edit") {
  if (typeof raw !== "string") bad("format");
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) bad("format");
  if (analysis.test(answer)) bad("unsafe");
  const fenced = extractSingleFencedJson(answer);
  if (fenced !== undefined) {
    return decodeStructured(fenced, kind);
  }
  if (jsonLike.test(answer)) {
    const trimmedRoot = extractSingleRootObject(answer);
    if (trimmedRoot !== undefined) {
      return decodeStructured(trimmedRoot, kind);
    }
    return decodeStructured(answer, kind);
  }
  const embedded = extractSingleRootObject(answer);
  if (embedded !== undefined) {
    return decodeStructured(embedded, kind);
  }
  return { kind: "text", message: answer } as const;
}
