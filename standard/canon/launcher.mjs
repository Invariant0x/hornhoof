#!/usr/bin/env node
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// The launcher of the system check (copied to <system>/bin/canon-check.mjs by release.mjs). It keeps no rules: it reads the
// pin of the project, verifies the pinned release by the hash in its id and only then loads the code of that release.
// Exit codes: 2 — refused before any check (no system folder, unknown or changed release, no pin).

export const sha256 = (data) => createHash("sha256").update(data).digest("hex");
export const RELEASE_ID = /^([0-9A-Za-z.]+)-([0-9a-f]{12})$/;
/** What a release hash does not cover: its own manifest and the toolchain link. */
export const skipInRelease = (rel) => rel === "release.json" || rel === "node_modules" || rel.startsWith("node_modules/");

/** Files of a folder as sorted relative paths; a link inside is an error (a release holds plain files). */
export function listFiles(dir, skip = () => false, prefix = "") {
  const out = [];
  for (const name of readdirSync(join(dir, prefix)).sort()) {
    const rel = prefix ? `${prefix}/${name}` : name;
    if (skip(rel)) continue;
    const stat = lstatSync(join(dir, rel));
    if (stat.isSymbolicLink()) throw new Error(`${rel}: a link inside a release is not allowed`);
    if (stat.isDirectory()) out.push(...listFiles(dir, skip, rel));
    else out.push(rel);
  }
  return out;
}

/** The hash of a tree: path and content hash of every file, sorted. */
export function hashTree(dir, skip = skipInRelease) {
  return sha256(listFiles(dir, skip).map((rel) => `${rel}\0${sha256(readFileSync(join(dir, rel)))}\n`).join(""));
}

/** A release is identified by its bytes, never by a caller-supplied folder name. */
export function readRelease(systemDir, releaseId) {
  const match = typeof releaseId === "string" && RELEASE_ID.exec(releaseId);
  if (!match) throw new Error("unknown release_id, a version and 12 hash characters are required");
  const dir = join(systemDir, "canon/releases", releaseId);
  const file = join(dir, "release.json");
  if (!existsSync(file)) throw new Error("unknown release_id " + releaseId + ": the system has no such release");
  if (lstatSync(dir).isSymbolicLink() || !lstatSync(file).isFile()) throw new Error("a release cannot be a link");
  const hash = hashTree(dir);
  if (hash.slice(0, 12) !== match[2]) throw new Error("release hash does not match release_id " + releaseId + ": the release was changed");
  const version = readFileSync(join(dir, "standard/VERSION"), "utf8").trim();
  if (version !== match[1]) throw new Error("the version in release_id does not match standard/VERSION");
  return { dir, hash, version, manifest: JSON.parse(readFileSync(file, "utf8")) };
}

const refuse = (message) => { console.error(`canon-check: refused: ${message}`); process.exit(2); };

async function main(argv) {
  const flag = (name) => { const i = argv.indexOf(name); return i < 0 ? null : (argv[i + 1] ?? null); };
  const root = argv.find((arg, i) => !arg.startsWith("--") && (i === 0 || !["--stage", "--system"].includes(argv[i - 1])));
  const systemDir = flag("--system") || process.env.CANON_SYSTEM_DIR;
  if (!systemDir) refuse("no system folder given (--system <folder> or CANON_SYSTEM_DIR)");
  if (!root) refuse("no project root given");
  let pin;
  try { pin = JSON.parse(readFileSync(join(root, "project.json"), "utf8")).canon; } catch { refuse("project.json cannot be read"); }
  if (!pin || typeof pin.release_id !== "string") refuse("project.json has no canon pin {version, release_id}");
  let release;
  try { release = readRelease(systemDir, pin.release_id); } catch (error) {
    refuse(error.message.includes("no such release") ? `${error.message}; bring the project to the current one: node ${join(systemDir, "project.mjs")} migrate ${root}` : error.message);
  }
  const { dir: releaseDir, hash } = release;
  // The checks of boundaries read TypeScript from the toolchain of the release (<release>/node_modules/typescript, a link made when the
  // release was built). The release names the version; without a package of that version nothing is checked and nothing passes.
  const named = release.manifest.toolchain?.typescript ?? null;
  let found = null;
  try { found = JSON.parse(readFileSync(join(releaseDir, "node_modules/typescript/package.json"), "utf8")).version; } catch { /* refused below */ }
  if (found === null) refuse(`typescript not found in the release (${join(releaseDir, "node_modules/typescript")}): boundaries cannot be checked without it`);
  if (named === null || named !== found) refuse(`the typescript version in the release (${found}) is not the one named in release.json (${named ?? "not named"})`);
  const module = await import(pathToFileURL(join(releaseDir, "standard/canon-check.mjs")).href);
  process.exitCode = await module.main({ argv, root, systemDir, releaseDir, releaseId: pin.release_id, hash });
}

const isCliEntry = (arg) => {
  if (!arg) return false;
  try { return realpathSync(arg) === realpathSync(fileURLToPath(import.meta.url)); } catch { return false; }
};
if (isCliEntry(process.argv[1])) await main(process.argv.slice(2));
