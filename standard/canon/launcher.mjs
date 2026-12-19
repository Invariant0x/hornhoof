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
    if (stat.isSymbolicLink()) throw new Error(`${rel}: ссылка внутри выпуска не допускается`);
    if (stat.isDirectory()) out.push(...listFiles(dir, skip, rel));
    else out.push(rel);
  }
  return out;
}

/** The hash of a tree: path and content hash of every file, sorted. */
export function hashTree(dir, skip = skipInRelease) {
  return sha256(listFiles(dir, skip).map((rel) => `${rel}\0${sha256(readFileSync(join(dir, rel)))}\n`).join(""));
}

const refuse = (message) => { console.error(`canon-check: отказ: ${message}`); process.exit(2); };

async function main(argv) {
  const flag = (name) => { const i = argv.indexOf(name); return i < 0 ? null : (argv[i + 1] ?? null); };
  const root = argv.find((arg, i) => !arg.startsWith("--") && (i === 0 || !["--stage", "--system"].includes(argv[i - 1])));
  const systemDir = flag("--system") || process.env.CANON_SYSTEM_DIR;
  if (!systemDir) refuse("не указана папка системы (--system <папка> или CANON_SYSTEM_DIR)");
  if (!root) refuse("не указан корень проекта");
  let pin;
  try { pin = JSON.parse(readFileSync(join(root, "project.json"), "utf8")).canon; } catch { refuse("project.json не читается"); }
  if (!pin || typeof pin.release_id !== "string") refuse("в project.json нет пина canon {version, release_id}");
  const match = RELEASE_ID.exec(pin.release_id);
  if (!match) refuse(`неизвестный release_id «${pin.release_id}»: ожидается <версия>-<12 hex>`);
  const releaseDir = join(systemDir, "canon/releases", pin.release_id);
  if (!existsSync(join(releaseDir, "release.json"))) refuse(`неизвестный release_id «${pin.release_id}»: выпуска нет в системе`);
  let hash;
  try { hash = hashTree(releaseDir); } catch (error) { refuse(`выпуск не читается: ${error.message}`); }
  if (hash.slice(0, 12) !== match[2]) refuse(`хеш выпуска не совпадает с release_id ${pin.release_id} (пересчитан ${hash.slice(0, 12)}): выпуск изменён`);
  // The checks of boundaries read TypeScript from the toolchain of the release (<release>/node_modules/typescript, a link made when the
  // release was built). The release names the version; without a package of that version nothing is checked and nothing passes.
  let named = null;
  try { named = JSON.parse(readFileSync(join(releaseDir, "release.json"), "utf8")).toolchain?.typescript ?? null; } catch { /* refused below */ }
  let found = null;
  try { found = JSON.parse(readFileSync(join(releaseDir, "node_modules/typescript/package.json"), "utf8")).version; } catch { /* refused below */ }
  if (found === null) refuse(`typescript не найден в выпуске (${join(releaseDir, "node_modules/typescript")}): проверка границ без него невозможна`);
  if (named === null || named !== found) refuse(`версия typescript в выпуске (${found}) не та, что названа в release.json (${named ?? "не названа"})`);
  const module = await import(pathToFileURL(join(releaseDir, "standard/canon-check.mjs")).href);
  process.exitCode = await module.main({ argv, root, systemDir, releaseDir, releaseId: pin.release_id, hash });
}

const isCliEntry = (arg) => {
  if (!arg) return false;
  try { return realpathSync(arg) === realpathSync(fileURLToPath(import.meta.url)); } catch { return false; }
};
if (isCliEntry(process.argv[1])) await main(process.argv.slice(2));
