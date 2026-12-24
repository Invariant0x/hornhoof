import type { WorkItem } from "@contract";
import { expect, test } from "vitest";

// Parity with the server rule (`document.rs` test `contract_task_with_every_stored_field_is_accepted`):
// the same stored fields, typed here by the contract and accepted there by the serde record.
// A field added to one side only fails that side's test. `action` is client-only and never stored.
const stored = {
  id: "t1",
  goalId: "g1",
  title: "Report",
  detail: "Chapter two",
  ownerIds: ["a", "b"],
  status: "blocked",
  dueOn: "2026-12-31",
  priority: "high",
  difficulty: 7,
  acceptanceCriteria: "Include signed summary",
  acceptance: {
    id: "acc:4:site:t1",
    acceptedBy: "owner",
    acceptedAt: 1700000000002,
    resultHash: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    outputAgentId: "a",
    outputAt: 1700000000001,
    difficulty: 7,
    goalId: "g1",
    contributions: [
      { memberId: "a", share: 60 },
      { memberId: "b", share: 40 },
    ],
  },
  reason: "Waiting for access",
  output: { text: "Draft", agentId: "a", at: 1700000000001 },
} satisfies WorkItem;

test("the stored task fields are exactly the contract's persisted ones", () => {
  expect(Object.keys(stored).sort()).toEqual([
    "acceptance",
    "acceptanceCriteria",
    "detail",
    "difficulty",
    "dueOn",
    "goalId",
    "id",
    "output",
    "ownerIds",
    "priority",
    "reason",
    "status",
    "title",
  ]);
  // The server reads this exact JSON text.
  expect(JSON.parse(JSON.stringify(stored))).toEqual(stored);
});
