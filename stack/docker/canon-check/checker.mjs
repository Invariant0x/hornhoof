import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { VARIANTS } from "./scenarios.mjs";

// The checker: the variants arrive read-only, the systems (release, approvals, evidence) are its own. Prints a row per variant.
const work = process.env.WORK_DIR ?? "/work";
const systems = { approved: process.env.SYSTEM_APPROVED ?? "/system-approved", unapproved: process.env.SYSTEM_UNAPPROVED ?? "/system-unapproved" };
let failed = 0;
for (const variant of VARIANTS) {
  const dir = join(work, variant.name);
  const system = systems[variant.system];
  const run = (flags) => spawnSync(process.execPath, [join(system, "bin/canon-check.mjs"), dir, "--stage", "feature", "--system", system, ...flags], { encoding: "utf8" });
  let result = run(variant.flags ?? []);
  if (variant.afterwards) result = run(variant.afterwards);
  const out = `${result.stdout}${result.stderr}`;
  const ok = result.status === variant.expect.code && variant.expect.text.test(out);
  if (!ok) failed++;
  console.log(`${ok ? "EXPECTED" : "FAILED  "} ${variant.name.padEnd(22)} code ${result.status} (expected ${variant.expect.code}) · ${variant.note}`);
  if (!ok) console.log(out.split("\n").map((line) => `    ${line}`).join("\n"));
}
console.log(failed ? `Failures: ${failed}` : "All substitutions rejected, the approved release accepted.");
process.exitCode = failed ? 1 : 0;
