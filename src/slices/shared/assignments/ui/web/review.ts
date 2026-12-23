import type {
  Directory,
  ReviewRefusalReason,
  TaskReview,
  TaskReviewStatus,
  WorkItem,
} from "@contract";

/**
 * F91: the independent review of a development task (one with a `repository`), as the server keeps it
 * (`assignments/logic/review.rs`). The server is the authority: it records the actual models, stamps
 * the time, annuls a review on a new result or a changed model, and refuses a verdict on another
 * version. Here are the owner client's helpers and the public projection for the bridge map.
 */
export type { TaskReview } from "@contract";
type ReviewStatus = TaskReviewStatus;

/** F91 R6: why the server refused a reviewer's turn before the model; the review keeps it as `refusal`. */
const REFUSALS: readonly ReviewRefusalReason[] = [
  "no_access",
  "no_packet",
  "sensitive_files",
  "submodule_changes",
  "binary_files",
  "non_text",
  "too_large",
  "copies_unavailable",
  "packet_facts_unavailable",
  "not_on_machine",
];

/** The refusal reason `code` names, when it is one this slice knows; anything else is none. */
export function refusal(code: string | undefined): ReviewRefusalReason | undefined {
  return REFUSALS.find((known) => known === code);
}

export const reviewOf = (task: WorkItem): TaskReview | undefined => task.review;
export const isDevelopment = (task: WorkItem): boolean => !!task.repository;

/** The author of the result, else the first assignee. */
export function authorOf(task: Pick<WorkItem, "output" | "ownerIds">): string | undefined {
  return task.output?.agentId ?? task.ownerIds[0];
}

/** The actual model of a crew member, as the server compares it: provider of the subscription and the
 * chosen model, `default` when none. Unknown without a subscription. */
export function modelOf(directory: Directory, id: string): string | undefined {
  const member = directory.members.find((m) => m.id === id);
  const provider = directory.subscriptions.find((s) => s.id === member?.subscriptionId)?.provider;
  if (!member || !provider?.trim()) return undefined;
  return `${provider}\u0000${member.model?.trim() ? member.model : "default"}`;
}

/** Who may review the task: an agent aboard, neither an assignee nor the author, on another known model. */
export function eligibleReviewers(task: WorkItem, directory: Directory): string[] {
  const author = authorOf(task);
  const theirs = author ? modelOf(directory, author) : undefined;
  if (!isDevelopment(task) || !theirs) return [];
  return directory.members
    .filter((m) => m.kind === "agent" && !m.excluded && m.id !== author && !task.ownerIds.includes(m.id))
    .filter((m) => {
      const model = modelOf(directory, m.id);
      return model !== undefined && model !== theirs;
    })
    .map((m) => m.id);
}

function withReview(tasks: readonly WorkItem[], taskId: string, review: TaskReview | undefined): WorkItem[] {
  return tasks.map((task) => {
    if (task.id !== taskId) return task;
    const { review: _old, ...rest } = task;
    return review ? { ...rest, review } : rest;
  });
}

/** Puts a reviewer on the task (`assigned`, nothing said yet). */
export function assignReviewer(tasks: readonly WorkItem[], taskId: string, reviewerId: string): WorkItem[] {
  return withReview(tasks, taskId, { reviewerId, status: "assigned" });
}

/** Whether the stored review approves the stored result. The server checks the hash and the models. */
export function reviewPassed(task: WorkItem): boolean {
  const review = reviewOf(task);
  return review?.status === "approved" && !!task.output && review.version?.at === task.output.at;
}

/**
 * For the bridge map (F92): who reviews whom, from the actual tasks. Open development tasks with a
 * review only; one pair per author and reviewer, with its latest status; a review of an older result
 * counts as `assigned`.
 */
export function teamReviews(
  tasks: readonly WorkItem[],
): { agentId: string; reviewerId: string; status: ReviewStatus }[] {
  const pairs = new Map<string, { agentId: string; reviewerId: string; status: ReviewStatus; at: number }>();
  for (const task of tasks) {
    const review = reviewOf(task);
    const agentId = authorOf(task);
    if (!review || !agentId || !isDevelopment(task) || task.status === "done" || task.status === "cancelled") continue;
    const stale = review.status !== "assigned" && review.version?.at !== task.output?.at;
    const status = stale ? "assigned" : review.status;
    const at = review.at ?? 0;
    const key = `${agentId}\u0000${review.reviewerId}`;
    const seen = pairs.get(key);
    if (!seen || at >= seen.at) pairs.set(key, { agentId, reviewerId: review.reviewerId, status, at });
  }
  return [...pairs.values()].map(({ at: _at, ...pair }) => pair);
}

