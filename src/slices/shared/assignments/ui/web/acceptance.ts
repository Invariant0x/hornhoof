import type { TaskAcceptance, TaskContribution, WorkItem } from "@contract";
import { copy } from "./copy";
import { handedIn } from "./handIn";

export const MIN_DIFFICULTY = 1;
export const MAX_DIFFICULTY = 10;
export const MAX_CRITERIA_CHARS = 2000;

export type AcceptanceErrorKey = "invalidDifficulty" | "invalidCriteria" | "invalidShares";

export function isDifficulty(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= MIN_DIFFICULTY &&
    value <= MAX_DIFFICULTY
  );
}

export function isCriteriaText(value: unknown): value is string {
  if (typeof value !== "string" || Array.from(value).length > MAX_CRITERIA_CHARS) return false;
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if ((code < 0x20 && code !== 0x09 && code !== 0x0a) || code === 0x7f) return false;
  }
  return true;
}

export function eligibleContributors(item: Pick<WorkItem, "ownerIds" | "output">): string[] {
  const out: string[] = [];
  const author = item.output?.agentId?.trim();
  if (author) out.push(author);
  for (const id of item.ownerIds) {
    if (id && !out.includes(id)) out.push(id);
  }
  return out;
}

export function equalContributions(
  ownerIds: readonly string[],
  outputAgentId?: string,
): TaskContribution[] {
  const allowed = eligibleContributors({
    ownerIds: [...ownerIds],
    output: outputAgentId ? { text: "", agentId: outputAgentId, at: 1 } : undefined,
  });
  if (!allowed.length) return [];
  const base = Math.floor(100 / allowed.length);
  const rem = 100 % allowed.length;
  return allowed.map((memberId, i) => ({ memberId, share: base + (i < rem ? 1 : 0) }));
}

export function validateContributions(
  contributions: readonly TaskContribution[],
  allowed: readonly string[],
): boolean {
  if (!contributions.length || !allowed.length) return false;
  const seen = new Set<string>();
  let sum = 0;
  for (const entry of contributions) {
    if (
      !entry ||
      typeof entry.memberId !== "string" ||
      !allowed.includes(entry.memberId) ||
      seen.has(entry.memberId) ||
      typeof entry.share !== "number" ||
      !Number.isInteger(entry.share) ||
      entry.share < 1 ||
      entry.share > 100
    ) {
      return false;
    }
    seen.add(entry.memberId);
    sum += entry.share;
  }
  return sum === 100;
}

export function canAcceptTask(
  item: Pick<WorkItem, "status" | "output" | "acceptance" | "handIn">,
  flags: { owner?: boolean; locked?: boolean; draft?: boolean; canWrite?: boolean },
): boolean {
  return (
    !!item.output &&
    // F91: work the server said it did not hand in is not offered for acceptance (the button reflects the
    // hand-in; the server's acceptance stands on its own facts).
    (!item.handIn || handedIn(item)) &&
    !item.acceptance &&
    !flags.locked &&
    !flags.draft &&
    Boolean(flags.canWrite) &&
    flags.owner === true &&
    (item.status === "active" || item.status === "pending")
  );
}

export function validateDraftMeta(
  draft: Pick<WorkItem, "difficulty" | "acceptanceCriteria">,
  fail: (key: AcceptanceErrorKey) => never,
): { difficulty?: number; acceptanceCriteria?: string } {
  if (draft.difficulty !== undefined && !isDifficulty(draft.difficulty)) {
    fail("invalidDifficulty");
  }
  let acceptanceCriteria: string | undefined;
  if (draft.acceptanceCriteria !== undefined) {
    if (!isCriteriaText(draft.acceptanceCriteria)) fail("invalidCriteria");
    const trimmed = draft.acceptanceCriteria.trim();
    if (trimmed) acceptanceCriteria = trimmed;
  }
  return {
    ...(draft.difficulty !== undefined ? { difficulty: draft.difficulty } : {}),
    ...(acceptanceCriteria ? { acceptanceCriteria } : {}),
  };
}

export function acceptItem(
  items: readonly WorkItem[],
  original: WorkItem,
  contributions?: readonly TaskContribution[],
  fail?: (key: "invalidStatus" | "invalidShares") => never,
  /** F91: the owner's reason to accept a development task without a valid review (a record only). */
  withoutReview?: string,
): WorkItem[] {
  const throwErr = (key: "invalidStatus" | "invalidShares"): never => {
    if (fail) fail(key);
    throw new Error(copy.en[key]);
  };
  const stored = items.find((t) => t.id === original.id);
  const output = stored?.output;
  if (!stored || !output || stored.acceptance) return throwErr("invalidStatus");
  const allowed = eligibleContributors(stored);
  const chosen = contributions?.length
    ? contributions.map((c) => ({ memberId: c.memberId, share: c.share }))
    : equalContributions(stored.ownerIds, output.agentId);
  if (!validateContributions(chosen, allowed)) return throwErr("invalidShares");
  const acceptance: TaskAcceptance = {
    id: "",
    acceptedBy: "",
    acceptedAt: 0,
    resultHash: "",
    outputAgentId: output.agentId,
    outputAt: output.at,
    ...(stored.difficulty !== undefined ? { difficulty: stored.difficulty } : {}),
    ...(stored.goalId ? { goalId: stored.goalId } : {}),
    contributions: chosen,
    ...(withoutReview?.trim() ? { acceptedWithoutReview: { reason: withoutReview.trim() } } : {}),
  };
  return items.map((t) => (t.id === stored.id ? { ...t, status: "done" as const, acceptance } : t));
}
