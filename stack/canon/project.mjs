// Begins a project by the canon, checks one, or brings one of an earlier release to the current one. The server lays this folder out for the agents at its start.
//   node project.mjs create --slug NAME --root DIR
//   node project.mjs check DIR
//   node project.mjs migrate DIR
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [command, ...rest] = process.argv.slice(2);
if (!command) {
  console.log("create --slug NAME --root DIR (any language, a screen only where people need one)\ncheck DIR (the canon's whole check of a project, for its release too)\nmigrate DIR");
  process.exit(0);
}
const [release] = readdirSync(join(here, "canon/releases"));
const own = join(rest[0] ?? "", "project.json");
if (command === "check" && existsSync(own)) {
  const pinned = JSON.parse(readFileSync(own, "utf8")).canon?.release_id;
  if (pinned && pinned !== release) {
    console.error(`The project keeps to an earlier release of the canon (${pinned}, now ${release}). Run \`node ${fileURLToPath(import.meta.url)} migrate ${rest[0]}\`, commit, then check.`);
    process.exit(1);
  }
}
const args = command === "check"
  ? [join(here, "bin/canon-check.mjs"), ...rest, "--system", here, "--trial"]
  : [join(here, "canon/releases", release, "standard/project.mjs"), command, ...(command === "migrate" ? ["--root"] : []), ...rest, "--system", here, "--release", release];
// 3 is a clean check by a release no owner has approved, which is what every ship has: not a failure.
const { status } = spawnSync(process.execPath, args, { stdio: "inherit" });
const clean = command === "check" && (status === 0 || status === 3);
if (clean) console.log("The project is clean.");
process.exit(clean ? 0 : (status ?? 1));
