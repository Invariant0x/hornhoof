import { mkdtempSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { buildRelease } from "../../../standard/release.mjs";
import { qaApprove } from "./scenarios.mjs";

// The rehearsal of the kit without containers: the same release, scenarios, executor and checker, on temporary folders.
// It shows the logic (check, refusal, evidence); the isolation between the containers is what Docker adds (see README.md).
const HERE = dirname(fileURLToPath(import.meta.url));
const repo = join(HERE, "../../..");
const base = mkdtempSync(join(tmpdir(), "canon-kit-"));
try {
  const toolchain = join(repo, "node_modules");
  buildRelease({ sourceRoot: repo, systemDir: join(base, "system-unapproved"), toolchain });
  const approved = buildRelease({ sourceRoot: repo, systemDir: join(base, "system-approved"), toolchain });
  qaApprove(join(base, "system-approved"), approved);
  const env = { ...process.env, WORK_DIR: join(base, "work"), VERSION: approved.version, RELEASE_ID: approved.release_id, STANDARD_DIR: join(repo, "standard"), SYSTEM_APPROVED: join(base, "system-approved"), SYSTEM_UNAPPROVED: join(base, "system-unapproved") };
  for (const script of ["executor.mjs", "checker.mjs"]) {
    const result = spawnSync(process.execPath, [join(HERE, script)], { env, encoding: "utf8", stdio: ["ignore", "inherit", "inherit"] });
    if (result.status !== 0) process.exitCode = result.status;
  }
} finally {
  spawnSync("chmod", ["-R", "u+w", base]);
  rmSync(base, { recursive: true, force: true });
}
