import type { Member } from "@contract";
import { expect, test } from "vitest";

// Parity with the server rule (`document.rs` test `contract_member_with_every_stored_field_is_accepted`).
const member = {
  id: "ada",
  name: "Ada",
  role: "Analyst",
  kind: "agent",
  subscriptionId: "s1",
  machineId: "m1",
  department: "Ops",
  managerId: "mira",
  skillsetVersion: 3,
  model: "gpt",
  effort: "high",
  prompt: "Check facts.",
  customSkills: [{ id: "custom-1", label: "Review", instruction: "Read the brief." }],
  skills: ["custom-1", "Планирование"],
  profiles: ["software"],
  photo: "data:image/png;base64,AAAA",
  avatar: 2,
} satisfies Member;

test("the member fields of the contract are the ones the server record keeps", () => {
  expect(Object.keys(member).sort()).toEqual(
    ["avatar", "customSkills", "department", "effort", "id", "kind", "machineId", "managerId", "model", "name", "photo", "profiles", "prompt", "role", "skills", "skillsetVersion", "subscriptionId"],
  );
});
