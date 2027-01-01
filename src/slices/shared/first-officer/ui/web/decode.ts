/** The plan as its card shows it; the block itself is what the server starts. */
export type Plan = {
  title: string;
  result: string;
  branches: { title: string; reason: string; tasks: { title: string; detail: string; role: string; criteria?: string }[] }[];
  departments: { name: string; purpose?: string }[];
};

// Nothing the captain writes is checked. Of the officer's text on the card the signs that would turn a line around
// or hide in it are dropped, not those that join an emoji; a real key is masked by the server before the block is
// written.
const hidden = /[^\P{Cc}\t\n]|[\u061c\u200b\u200e\u200f\u2028-\u202e\u2066-\u2069\ufeff\p{Cs}]/gu;

function bad(): never {
  throw new Error("Invalid proposal");
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v && typeof v === "object" && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype);
}

// Whatever can be kept is taken, and whole: only signs out of place are dropped.
function text(v: unknown, multiline = false) {
  if (typeof v !== "string") bad();
  let s = v.normalize("NFC").replace(hidden, "");
  if (!multiline) s = s.replace(/[\n\t]+/g, " ");
  s = s.trim();
  if (!s) bad();
  return s;
}

const rows = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) && v.every(isPlainObject) ? v : bad());

// The block is the server's own writing of what it read: nothing in it needs repair here.
export function decodePlan(raw: string): Plan {
  const plan: unknown = JSON.parse(raw);
  if (!isPlainObject(plan)) bad();
  return {
    title: text(plan.title),
    result: text(plan.result, true),
    branches: rows(plan.branches).map((branch) => ({
      title: text(branch.title),
      reason: text(branch.reason, true),
      tasks: rows(branch.tasks).map((task) => ({
        title: text(task.title),
        detail: text(task.detail, true),
        role: text(task.role),
        ...(typeof task.criteria === "string" && task.criteria.trim() ? { criteria: text(task.criteria, true) } : {}),
      })),
    })),
    departments: (Array.isArray(plan.departments) ? plan.departments : [])
      .filter(isPlainObject)
      .filter((d) => typeof d.name === "string" && d.name.trim())
      .map((d) => ({
        name: text(d.name),
        ...(typeof d.purpose === "string" && d.purpose.trim() ? { purpose: text(d.purpose, true) } : {}),
      })),
  };
}
