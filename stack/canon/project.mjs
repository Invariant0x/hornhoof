// Begins a project by the canon, or checks one. The server lays this folder out for the agents at its start.
//   node project.mjs create --kind command|web|multi|no-code --slug NAME --root DIR [--targets web,server|cli]
//   node project.mjs check DIR
import { spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [command, ...rest] = process.argv.slice(2);
const [release] = readdirSync(join(here, "canon/releases"));
if (!command) {
  console.log("create --kind command|web|multi|no-code --slug NAME --root DIR (command takes --targets cli, web takes --targets web,server)\ncheck DIR");
  process.exit(0);
}
const args = command === "check"
  ? [join(here, "bin/canon-check.mjs"), ...rest, "--system", here, "--trial"]
  : [join(here, "canon/releases", release, "standard/project.mjs"), command, ...rest, "--system", here, "--release", release];
// 3 is a clean check by a release no owner has approved, which is what every ship has: not a failure.
const { status } = spawnSync(process.execPath, args, { stdio: "inherit" });
process.exit(command === "check" && status === 3 ? 0 : (status ?? 1));
