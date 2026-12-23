import { balancedObjects } from "#api";
import { parseDifficulty } from "./difficulty";
import { classifyRole, cleanRoleLabel, fold, isReservedSkillId } from "./roles";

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
  | "role"
  | "skill"
  | "difficulty"
  | "branch-count"
  | "duplicate"
  | "department"
  | "now"
  | "unsafe"
  | "length";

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

// Common public http(s)/www source URLs are allowed in normal conversation as
// plain text only (never loaded). Internal hosts, non-web schemes, credentials,
// query secrets and contact details remain blocked everywhere.
const sensitive =
  /(?:ftp|file|javascript|vbscript|mailto|blob|ssh):|data:(?:image|text|application)\/|localhost\b|\.(?:local|localhost|internal|invalid|lan|home\.arpa)\b|\/api\/|\[[0-9a-f]*:[0-9a-f]*:[0-9a-f:]*\]|(?:\d{1,3}\.){3}\d{1,3}|[\w.+-]+@[\w.-]+|[?&#](?:access_?token|id_?token|refresh_?token|auth|api_?key|key|token|secret|password|passcode|pass|pwd|session|sid|jwt|sig|signature|credential|private_?key)=|(?:api[\s_-]?key|password|passcode|secret|token|пароль|токен|секрет|ключ\s*(?:api|доступа)|senha|chave\s*(?:de\s+)?(?:api|acesso))\s*[:=]|(?:private key|seed phrase|фраза восстановления|chave privada|frase de recuperação)|(?:sk-|ghp_|github_pat_|xox[baprs]-)[\w-]{10,}|bearer\s+[\w.-]+|[a-f\d]{40,}|(?:\d[ ()+-]*){10}/iu;
const link = /(?:https?|ftp):|www\./iu;

export function restricted(value: string): boolean {
  if (sensitive.test(value.normalize("NFKC"))) return true;
  for (const ch of value) {
    const n = ch.codePointAt(0)!;
    if (
      (n < 32 && n !== 9 && n !== 10) ||
      (n >= 127 && n <= 159) ||
      (n >= 0x200b && n <= 0x200f) ||
      (n >= 0x2028 && n <= 0x202e) ||
      (n >= 0x2066 && n <= 0x2069) ||
      (n >= 0xd800 && n <= 0xdfff) ||
      n === 0xfeff ||
      n === 0x061c
    )
      return true;
  }
  return false;
}

function bad(issue: ProposalIssue = "format"): never {
  throw new ProposalError(issue);
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v && typeof v === "object" && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype);
}

// Accept display text only. No action, identity, status or URL supplied by
// the model can be attached to a task or role.
function obj(v: unknown, keys: string[], optional: string[] = []): Record<string, unknown> {
  if (!isPlainObject(v)) bad("structure");
  const fields = Object.keys(v);
  if (keys.some((k) => !Object.hasOwn(v, k))) bad("structure");
  if (fields.some((k) => !keys.includes(k) && !optional.includes(k))) bad("structure");
  return v;
}

function text(v: unknown, max: number, multiline = false) {
  if (typeof v !== "string") bad("structure");
  if (restricted(v) || link.test(v.normalize("NFKC"))) bad("unsafe");
  const s = v.normalize("NFC").trim();
  if (!s) bad("structure");
  if ([...s].length > max) bad("length");
  if (/[<>\x60]|\]\s*\(|&#?\w+;/.test(s) || (!multiline && /[\n\t]/.test(s))) bad("unsafe");
  return s;
}

function arr(v: unknown, min: number, max: number, issue: ProposalIssue = "structure"): unknown[] {
  if (!Array.isArray(v) || v.length < min || v.length > max) bad(issue);
  return v;
}

function unique(a: string[]) {
  if (new Set(a.map(fold)).size !== a.length) bad("duplicate");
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
  if (typeof raw !== "string" || raw.length > 8000) bad("length");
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

function envelope(raw: string, keys: string[], wrappers: string[] = [], optional: string[] = []) {
  const data = unwrap(parse(raw), wrappers);
  const message = isPlainObject(data) && Object.hasOwn(data, "message");
  return obj(data, message ? [...keys, "message"] : keys, optional);
}

function speech(record: Record<string, unknown>) {
  return Object.hasOwn(record, "message") ? { message: text(record.message, 700, true) } : {};
}

export function decodeEdit(raw: string): Edit {
  const edit = envelope(raw, ["title", "reason"], ["edit", "subgoal"]);
  return { title: text(edit.title, 140), reason: text(edit.reason, 360, true), ...speech(edit) };
}

function decodeSkills(value: unknown): string[] {
  if (value === undefined || value === null) return [];
  const rawList = typeof value === "string" ? (value.trim() ? [value] : []) : arr(value, 0, 3, "skill");
  const skills = rawList.map((s) => {
    const rawText = text(s, 48);
    if (isReservedSkillId(rawText)) bad("skill");
    const clean = rawText.replace(/_+/g, " ").trim();
    if (!clean || isReservedSkillId(clean)) bad("skill");
    return clean;
  });
  unique(skills);
  return skills;
}

// A reference to a task of this plan: its 1-based number, as a number or digits. Anything else refuses the proposal.
function taskNumber(value: unknown, count: number, issue: ProposalIssue = "department"): number {
  const n = typeof value === "number" ? value : typeof value === "string" && /^\d{1,2}$/.test(value.trim()) ? Number(value) : NaN;
  if (!Number.isInteger(n) || n < 1 || n > count) bad(issue);
  return n;
}

// Marks are optional. A number that is not a task of the plan, a repeat or a fourth one refuses the whole proposal.
function decodeNow(value: unknown, count: number): number[] | undefined {
  if (value === undefined || value === null) return;
  const marks = arr(value, 0, 3, "now").map((ref) => taskNumber(ref, count, "now"));
  if (new Set(marks).size !== marks.length) bad("now");
  return marks.length ? marks : undefined;
}

// Departments are optional. A name repeated (folded), a task in two departments, a lead outside its own tasks or a
// reference that is not a task of the plan refuses the whole proposal, as a wrong task does.
function decodeDepartments(value: unknown, count: number): PlanDepartmentDraft[] | undefined {
  if (value === undefined || value === null) return;
  const list = arr(value, 0, 3, "department");
  if (!list.length) return;
  const used = new Set<number>();
  const departments = list.map((item) => {
    const department = obj(item, ["name", "purpose", "tasks"], ["lead"]);
    const tasks = arr(department.tasks, 1, 8, "department").map((ref) => taskNumber(ref, count));
    if (new Set(tasks).size !== tasks.length || tasks.some((n) => used.has(n))) bad("department");
    for (const n of tasks) used.add(n);
    const blank = department.lead === undefined || department.lead === null || department.lead === "";
    const lead = blank ? undefined : taskNumber(department.lead, count);
    if (lead !== undefined && !tasks.includes(lead)) bad("department");
    return {
      name: text(department.name, 80),
      purpose: text(department.purpose, 400, true),
      ...(lead !== undefined ? { lead } : {}),
      tasks,
    };
  });
  unique(departments.map((d) => d.name));
  return departments;
}

export function decodePlan(raw: string): Plan {
  const plan = envelope(raw, ["title", "result", "branches"], ["plan", "proposal"], ["departments", "now"]);
  const branches = arr(plan.branches, 1, 4).map((b) => {
    const branch = obj(b, ["title", "reason", "tasks"]);
    const tasks = arr(branch.tasks, 1, 3).map((t) => {
      const task = obj(t, ["title", "detail", "role", "difficulty"], ["skills", "criteria", "area"]);
      const difficulty = parseDifficulty(task.difficulty);
      if (difficulty === undefined) bad("difficulty");
      const criteria = task.criteria !== undefined ? text(task.criteria, 300, true) : undefined;
      const skills = decodeSkills(task.skills);
      const rawRole = text(task.role, 64);
      if (classifyRole(rawRole).kind === "invalid") bad("role");
      const role = cleanRoleLabel(rawRole);
      if (!role || classifyRole(role).kind === "invalid") bad("role");
      // Optional and never fatal: only an id-shaped value is kept.
      const area = typeof task.area === "string" ? task.area.trim().toLowerCase() : "";
      return {
        title: text(task.title, 140),
        detail: text(task.detail, 500, true),
        role,
        skills,
        difficulty,
        ...(criteria !== undefined ? { criteria } : {}),
        ...(/^[a-z0-9][a-z0-9-]{0,39}$/.test(area) ? { area } : {}),
      };
    });
    return { title: text(branch.title, 140), reason: text(branch.reason, 360, true), tasks };
  });
  const tasks = branches.flatMap((branch) => branch.tasks);
  if (tasks.length > 8) bad("structure");
  unique(tasks.map((t) => t.title));
  unique(branches.map((b) => b.title));
  const departments = decodeDepartments(plan.departments, tasks.length);
  const now = decodeNow(plan.now, tasks.length);
  return {
    title: text(plan.title, 140),
    result: text(plan.result, 700, true),
    branches,
    ...(departments ? { departments } : {}),
    ...(now ? { now } : {}),
    ...speech(plan),
  };
}

const analysis = /<\|[^|\r\n]{1,64}\|>|<\/?(?:think|thinking|analysis|reasoning|thought)\b[^>]*>/iu;
const jsonLike = /^(?:(?:\[|\{)|\x60{3}(?:json\b|\s*(?:\[|\{)))/i;
const CHAT_WRAPPER_KEYS = new Set(["message", "reply", "text", "answer", "response"]);

function validSafeMessage(value: unknown): string | undefined {
  if (typeof value !== "string") return;
  const message = value.replace(/\r\n?/g, "\n").trim();
  if (
    !message ||
    [...message].length > 8000 ||
    restricted(message) ||
    analysis.test(message) ||
    jsonLike.test(message)
  )
    return;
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
  if (typeof raw !== "string" || [...raw].length > 8000) bad("length");
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) bad("format");
  if (!jsonLike.test(answer)) {
    if (restricted(answer) || analysis.test(answer)) bad("unsafe");
    return answer;
  }
  const message = extractMessage(answer, false);
  if (!message) bad("format");
  return message;
}

export function decodeMessageWrapper(raw: string): string | undefined {
  if (typeof raw !== "string" || [...raw].length > 8000) return;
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
  if ([...outside].length > 240 || /[{}[\]\x60]/.test(outside) || restricted(outside) || analysis.test(outside)) {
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
  if (outside && (/[{}\x60]/.test(outside) || restricted(outside) || analysis.test(outside))) {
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
  if (kind === "child" && plan.departments) bad("department");
  if (kind === "child" && plan.now) bad("now");
  return { kind: "plan", message: plan.message ?? plan.title, plan } as const;
}

// Only a complete response in the proposal format may open Review.
// Never scan ordinary prose for fragments that happen to resemble tasks.
export function decodeReply(raw: string, kind: "main" | "child" | "edit") {
  if (typeof raw !== "string" || [...raw].length > 8000) bad("length");
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) bad("format");
  if (restricted(answer) || analysis.test(answer)) bad("unsafe");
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
