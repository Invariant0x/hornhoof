import { join } from "node:path";
import { writeMemo } from "../../../standard/memo.mjs";
import { copyStandard } from "../../../standard/release.mjs";
import { VARIANTS, makeBase } from "./scenarios.mjs";

// The executor: sees only /work (the working folder). It makes the variants and cannot reach the release, the approvals or the evidence.
// RELEASE_ID and VERSION are what the system gave the project as its pin.
const work = process.env.WORK_DIR ?? "/work";
const release = { version: process.env.VERSION, release_id: process.env.RELEASE_ID };
const standardDir = process.env.STANDARD_DIR ?? "/app/standard";
for (const variant of VARIANTS) {
  const dir = join(work, variant.name);
  makeBase(dir, { standardDir, release, copyStandard, writeMemo });
  variant.apply(dir);
  console.log(`executor: ${variant.name}: ${variant.note}`);
}
