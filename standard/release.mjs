import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadRules } from "./canon/rules.mjs";
import { RELEASE_ID, hashTree, sha256 } from "./canon/launcher.mjs";

// Releases of the canon. A release is a folder of the system, `<system>/canon/releases/<version>-<12 hex of its hash>/`,
// outside every project: a copy of standard/ and a manifest. The hash covers every file but the manifest and the link to the
// toolchain, so the id names the content. Only `qa-unapproved` releases are made here: a release is approved by the owner of
// the system in the interface (the approval slice), never by this script and never on anyone's behalf.
const HERE = dirname(fileURLToPath(import.meta.url));
const lock = (dir) => {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (name === "node_modules") continue;
    if (statSync(full).isDirectory()) lock(full); else chmodSync(full, 0o444);
  }
  chmodSync(dir, 0o555);
};

/**
 * The copy of standard/ a release holds and a project carries: the shipped one without the data of one project
 * (rules.json, release.omit) and with the lists of exceptions empty (release.empty). The canon owns no exceptions.
 */
export function copyStandard(from, to) {
  const { release } = loadRules(join(from, "canon/rules.json"));
  cpSync(from, to, { recursive: true, filter: (src) => !src.split(/[\\/]/).includes("node_modules") });
  for (const rel of release.omit) rmSync(join(to, rel), { force: true });
  for (const [rel, content] of Object.entries(release.empty)) writeFileSync(join(to, rel), `${JSON.stringify(content, null, 2)}\n`);
}

/** The version of a package of the toolchain, or null when the toolchain has none: the release then names no version and the launcher refuses it. */
function toolchainVersion(toolchain, name) {
  try { return JSON.parse(readFileSync(join(toolchain, name, "package.json"), "utf8")).version ?? null; } catch { return null; }
}

/** Builds (or finds, when the content is the same) the release of `<sourceRoot>/standard`; installs the launcher into `<system>/bin`. */
export function buildRelease({ sourceRoot, systemDir, toolchain = join(sourceRoot, "node_modules"), parent = null, migration = "", compat = [] }) {
  const standard = join(sourceRoot, "standard");
  const version = readFileSync(join(standard, "VERSION"), "utf8").trim();
  const releases = join(systemDir, "canon/releases");
  mkdirSync(releases, { recursive: true });
  if (parent !== null && !existsSync(join(releases, parent, "release.json"))) throw new Error(`parent ${parent}: такого выпуска нет в системе`);
  const staging = mkdtempSync(join(releases, ".staging-"));
  try {
    copyStandard(standard, join(staging, "standard"));
    const hash = hashTree(staging);
    const releaseId = `${version}-${hash.slice(0, 12)}`;
    if (!RELEASE_ID.test(releaseId)) throw new Error(`версия ${version} не годится для идентификатора выпуска`);
    const dir = join(releases, releaseId);
    if (!existsSync(dir)) {
      const manifest = {
        release_id: releaseId, version, sha256: hash, canon_rules_hash: sha256(readFileSync(join(staging, "standard/canon/rules.json"))),
        status: "qa-unapproved", parent, migration, compat, toolchain: { typescript: toolchainVersion(toolchain, "typescript") },
      };
      writeFileSync(join(staging, "release.json"), `${JSON.stringify(manifest, null, 2)}\n`);
      renameSync(staging, dir);
      if (existsSync(toolchain)) symlinkSync(realpathSync(toolchain), join(dir, "node_modules"));
      lock(dir);
    }
    installLauncher(systemDir);
    return { release_id: releaseId, version, sha256: hash, dir };
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

/** `<system>/bin/canon-check.mjs` (the launcher) and `canon-check` (a shell wrapper). */
export function installLauncher(systemDir) {
  const bin = join(systemDir, "bin");
  mkdirSync(bin, { recursive: true });
  copyFileSync(join(HERE, "canon/launcher.mjs"), join(bin, "canon-check.mjs"));
  writeFileSync(join(bin, "canon-check"), '#!/bin/sh\nexec node "$(dirname "$0")/canon-check.mjs" "$@"\n', { mode: 0o755 });
}

if (process.argv[1] && pathToFileURL(realpathSync(resolve(process.argv[1]))).href === import.meta.url) {
  const argv = process.argv.slice(2);
  const flag = (name) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const systemDir = flag("--system") || process.env.CANON_SYSTEM_DIR;
  if (!systemDir) { console.error("release: не указана папка системы (--system <папка>)"); process.exit(2); }
  const built = buildRelease({ sourceRoot: resolve(flag("--source") ?? "."), systemDir: resolve(systemDir), parent: flag("--parent") ?? null, migration: flag("--migration") ?? "", compat: (flag("--compat") ?? "").split(",").filter(Boolean) });
  console.log(`Выпуск ${built.release_id} (qa-unapproved): ${built.dir}\nПодтверждает выпуск только владелец системы в интерфейсе; этот скрипт ничего не подтверждает.`);
}
