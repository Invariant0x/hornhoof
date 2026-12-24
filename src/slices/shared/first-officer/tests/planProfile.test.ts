import { expect, test } from "vitest";
import { decodePlan } from "../ui/web/decode";

// F06 P4 (Liza 21.12, option b): a task of the officer's plan may name the catalog profile its role needs, as `area`
// (`profile` stays refused: view.test, the model never names a subscription profile).
// Optional; anything that is not a profile id is dropped without failing the plan. Which ids exist is the crew's
// catalog: a hire keeps only those (crew staffPlan), and only a member already holding the id matches it (plan.ts).
const task = { title: "Write the API", detail: "Endpoints for orders", criteria: "Tests pass", difficulty: "5", role: "Backend developer", skills: [] };
const answer = (extra: Record<string, unknown>) =>
  JSON.stringify({ title: "Shop", result: "A shop", branches: [{ title: "Backend", reason: "Orders", tasks: [{ ...task, ...extra }] }] });
const first = (raw: string) => decodePlan(raw).branches[0]?.tasks[0];

test("a task keeps the profile id the plan names for its role", () => {
  expect(first(answer({ area: "software" }))?.area).toBe("software");
  expect(first(answer({ area: " Data-Analytics " }))?.area).toBe("data-analytics");
});

test("no profile, or anything that is not an id, leaves the task without one and the plan still decodes", () => {
  expect(first(answer({}))).not.toHaveProperty("area");
  for (const area of ["Software development", "", 7, null, ["software"], "a".repeat(41), "../software"])
    expect(first(answer({ area }))).not.toHaveProperty("area");
});
