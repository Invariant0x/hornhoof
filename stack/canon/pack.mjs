// Packs the canon of new projects into dist/canon.tgz: its release, the TypeScript its check reads, its text and the
// command. It lies beside the web client, so a downloaded version of the server brings it too.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, renameSync, rmSync, unlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { buildRelease } from "../../standard/release.mjs";

const repo = fileURLToPath(new URL("../..", import.meta.url));
const system = mkdtempSync(join(tmpdir(), "canon-"));
const typescript = join(system, "toolchain/typescript");
mkdirSync(join(typescript, "lib"), { recursive: true });
for (const file of ["package.json", "lib/typescript.js"]) copyFileSync(join(repo, "node_modules/typescript", file), join(typescript, file));
const { dir } = buildRelease({ sourceRoot: repo, systemDir: system, toolchain: join(system, "toolchain") });
// A release is locked and links to its toolchain by a full path; the packed one is moved and laid out anew.
execFileSync("chmod", ["-R", "u+w", system]);
unlinkSync(join(dir, "node_modules"));
renameSync(join(system, "toolchain"), join(dir, "node_modules"));
mkdirSync(join(system, "evidence"), { recursive: true });
copyFileSync(join(repo, "decisions/canon-for-projects.md"), join(system, "canon-for-projects.md"));
copyFileSync(join(repo, "stack/canon/project.mjs"), join(system, "project.mjs"));
execFileSync("tar", ["-czf", join(repo, "dist/canon.tgz"), "-C", system, "."], { env: { ...process.env, COPYFILE_DISABLE: "1" } });
rmSync(system, { recursive: true, force: true });
