/** The plan as its card shows it; the block itself is what the server starts. */
export type Plan = {
  title: string;
  result: string;
  branches: { title: string; reason: string; tasks: { title: string; detail: string; role: string; criteria?: string }[] }[];
  departments: { name: string; purpose: string }[];
};

// Nothing the captain writes is checked. Of the officer's text on the card only a real key is masked, by its
// known form, and the signs that would turn a line around or hide in it are dropped.
const key = /(?<![\w-])(?:sk-|ghp_|github_pat_|xox[baprs]-)[\w-]{10,}/g;
const hidden = /[^\P{Cc}\t\n]|[\u061c\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff\p{Cs}]/gu;

function bad(): never {
  throw new Error("Invalid proposal");
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v && typeof v === "object" && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype);
}

// Whatever can be kept is taken: a key is masked, markup and signs out of place are dropped, a long text is cut.
function text(v: unknown, max: number, multiline = false) {
  if (typeof v !== "string") bad();
  let s = v.normalize("NFC").replace(key, "…").replace(/[<>\x60]/g, "").replace(hidden, "");
  if (!multiline) s = s.replace(/[\n\t]+/g, " ");
  s = s.trim();
  if (!s) bad();
  return [...s].slice(0, max).join("").trim();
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
  if (typeof raw !== "string") bad();
  const source = raw.trim();
  const fence = /^\x60{3}(?:json)?[ \t]*(?:\r?\n|\s)([\s\S]*?)\r?\n?[ \t]*\x60{3}$/i.exec(source);
  const body = (fence ? fence[1]! : source).trim();
  if (!body) bad();
  try {
    return JSON.parse(body) as unknown;
  } catch {
    try {
      return JSON.parse(repairJsonSyntax(body)) as unknown;
    } catch {
      bad();
    }
  }
}

const rows = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) && v.every(isPlainObject) ? v : bad());

// The block is the server's own writing of what it read: nothing in it needs repair here.
export function decodePlan(raw: string): Plan {
  const plan: unknown = JSON.parse(raw);
  if (!isPlainObject(plan)) bad();
  return {
    title: text(plan.title, 140),
    result: text(plan.result, 700, true),
    branches: rows(plan.branches).map((branch) => ({
      title: text(branch.title, 140),
      reason: text(branch.reason, 360, true),
      tasks: rows(branch.tasks).map((task) => ({
        title: text(task.title, 140),
        detail: text(task.detail, 500, true),
        role: text(task.role, 64),
        ...(typeof task.criteria === "string" && task.criteria.trim() ? { criteria: text(task.criteria, 300, true) } : {}),
      })),
    })),
    departments: (Array.isArray(plan.departments) ? plan.departments : [])
      .filter(isPlainObject)
      .filter((d) => typeof d.name === "string" && d.name.trim() && typeof d.purpose === "string" && d.purpose.trim())
      .map((d) => ({ name: text(d.name, 80), purpose: text(d.purpose, 400, true) })),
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

function extractMessage(answer: string): string | undefined {
  let data: unknown;
  try {
    data = parse(answer);
  } catch {
    return;
  }
  if (!isPlainObject(data)) return;
  const keys = Object.keys(data);
  if (Object.hasOwn(data, "message")) return validSafeMessage(data.message);
  if (keys.length === 1 && CHAT_WRAPPER_KEYS.has(keys[0]!)) return validSafeMessage(data[keys[0]!]);
  return;
}

// Ordinary conversation accepts plain display text. If a model insists on
// returning a JSON wrapper, only its own safe message field is used — never
// analysis tokens, schema fields or unvalidated proposals.
export function decodeChat(raw: string): string {
  if (typeof raw !== "string") bad();
  const answer = raw.replace(/\r\n?/g, "\n").trim();
  if (!answer) bad();
  if (!jsonLike.test(answer)) {
    if (analysis.test(answer)) bad();
    return answer;
  }
  const message = extractMessage(answer);
  if (!message) bad();
  return message;
}
