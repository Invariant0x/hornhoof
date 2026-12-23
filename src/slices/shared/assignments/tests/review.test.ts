import { expect, test } from "vitest";
import type { Directory, Member, TaskReview, TaskReviewStatus, WorkItem } from "@contract";
import {
  eligibleReviewers,
  reviewPassed,
  teamReviews,
} from "../ui/web/review";
import * as entry from "../ui/web/index";

const dev = (extra: Partial<WorkItem> = {}): WorkItem => ({
    id: "t1",
    title: "Build",
    detail: "",
    ownerIds: ["a", "b"],
    status: "active",
    repository: { departmentId: "d1", repositoryId: "r1" },
    output: { text: "Patch v1", agentId: "a", at: 1000 },
    ...extra,
  });

const agent = (id: string, subscriptionId?: string, model?: string, extra: Partial<Member> = {}): Member => ({
  id,
  name: id,
  role: "",
  kind: "agent",
  ...(subscriptionId ? { subscriptionId } : {}),
  ...(model !== undefined ? { model } : {}),
  ...extra,
});

const directory: Directory = {
  members: [
    agent("a", "s1", "opus", { managerId: "lead" }),
    agent("b", "s2", "gpt"),
    agent("r", "s2", "gpt"),
    agent("same", "s1", "opus"),
    agent("twin", "s1", " "),
    agent("nobody"),
    agent("gone", "s2", "mini", { excluded: { at: 1, by: "captain" } }),
    agent("lead", "s1", "opus"),
    { id: "captain", name: "Captain", role: "", kind: "human" },
  ],
  subscriptions: [
    { id: "s1", name: "Claude", provider: "Claude", ownerId: "captain", enabled: true },
    { id: "s2", name: "Codex", provider: "Codex", ownerId: "captain", enabled: true },
  ],
  machines: [],
};

test("only an agent aboard on another known model, not an assignee or the author, may review", () => {
  // twin has no model chosen: Claude/default is another model than Claude/opus.
  expect(eligibleReviewers(dev(), directory)).toEqual(["r", "twin"]);
  // Not a development task: no review at all.
  expect(eligibleReviewers(dev({ repository: undefined }), directory)).toEqual([]);
  // The author's model unknown: nobody, the server would refuse it anyway.
  expect(eligibleReviewers(dev({ output: { text: "x", agentId: "nobody", at: 1 }, ownerIds: ["nobody"] }), directory)).toEqual([]);
});

test("teamReviews: open development tasks only, one pair per author and reviewer, stale as assigned", () => {
  const review = (status: TaskReviewStatus, at: number, versionAt = 1000): TaskReview => ({
    reviewerId: "r",
    status,
    at,
    ...(status === "assigned" ? {} : { version: { resultHash: "h", at: versionAt } }),
  });
  const tasks = [
    dev({ id: "t1", review: review("changes", 5) }),
    dev({ id: "t2", review: review("approved", 9) }),
    dev({ id: "t3", review: review("approved", 3), status: "done" }),
    dev({ id: "t4", review: review("approved", 3), repository: undefined }),
    dev({ id: "t5", output: { text: "x", agentId: "b", at: 2000 }, ownerIds: ["b"], review: review("approved", 4) }),
    dev({ id: "t6" }),
  ];
  expect(teamReviews(tasks)).toEqual([
    { agentId: "a", reviewerId: "r", status: "approved" },
    { agentId: "b", reviewerId: "r", status: "assigned" },
  ]);
  expect(teamReviews([])).toEqual([]);
  expect(entry.teamReviews).toBe(teamReviews);
});

test("an acceptance without review is a record of the owner's decision, never a passed review", () => {
  const marked = dev({
    status: "done",
    review: { reviewerId: "r", status: "changes", version: { resultHash: "h", at: 1000 }, notes: "n", at: 5 },
    acceptance: {
      id: "acc",
      acceptedBy: "captain",
      acceptedAt: 9,
      resultHash: "h",
      outputAgentId: "a",
      outputAt: 1000,
      contributions: [{ memberId: "a", share: 100 }],
      acceptedWithoutReview: { reason: "Hotfix", review: "not_approved" },
    },
  });
  expect(reviewPassed(marked)).toBe(false);
  expect(reviewPassed(dev({ ...marked, review: undefined }))).toBe(false);
  // Reopened after the mark, the pair still shows the review as it is, not approved.
  expect(teamReviews([{ ...marked, status: "active" }])).toEqual([{ agentId: "a", reviewerId: "r", status: "changes" }]);
});
