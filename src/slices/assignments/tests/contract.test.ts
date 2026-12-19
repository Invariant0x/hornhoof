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
  reason: "Waiting for access",
  output: { text: "Draft", agentId: "a", at: 1700000000001 },
} satisfies WorkItem;

test("the stored task fields are exactly the contract's persisted ones", () => {
  expect(Object.keys(stored).sort()).toEqual(
    ["detail", "dueOn", "goalId", "id", "output", "ownerIds", "priority", "reason", "status", "title"],
  );
  // The server reads this exact JSON text.
  expect(JSON.parse(JSON.stringify(stored))).toEqual(stored);
});
