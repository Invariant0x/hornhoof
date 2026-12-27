import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { completeCanonErrors } from "./canon.mjs";
import { PROJECT_FILE, loadRules } from "./canon/rules.mjs";
import { listFiles, readRelease, sha256 } from "./canon/launcher.mjs";
import { writeMemo } from "./memo.mjs";
import { standardRoot } from "./canon-check.mjs";

// The generator of projects: any language, a screen only where people need one. What it creates comes from
// standard/canon/rules.json (kinds.project.generate) and standard/template/project/; it writes no code. A project is
// the rules plus a project.json: project_id (permanent), title, owner, kind and the pin of the release of the canon.
const KIND = "project";

const fail = (message) => { throw new Error(message); };
const render = (text, values) => text.replace(/\{\{(\w+)\}\}/g, (_, key) => values[key] ?? fail(`template: no value for {{${key}}}`));

function copyTree(from, to) {
  const copied = [];
  for (const rel of listFiles(from)) {
    mkdirSync(dirname(join(to, rel)), { recursive: true });
    writeFileSync(join(to, rel), readFileSync(join(from, rel)));
    copied.push(rel);
  }
  return copied;
}

// Atomic work: what a zone held before is kept in memory; if the work fails, every file and folder it added is removed and every
// file it changed is written back, so a refusal leaves the tree byte for byte as it was. The zones may not exist yet.
const SKIPPED = new Set(["node_modules", ".git", "target"]);
function snapshot(zone) {
  if (!existsSync(zone)) return { zone, absent: true };
  const entries = new Map();
  const walk = (dir) => { for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIPPED.has(entry.name)) continue;
    const path = join(dir, entry.name);
    if (entry.isDirectory()) { entries.set(path, null); walk(path); } else entries.set(path, readFileSync(path));
  } };
  walk(zone);
  return { zone, entries };
}
function restore({ zone, absent, entries }) {
  if (absent) return rmSync(zone, { recursive: true, force: true });
  const now = [];
  const walk = (dir) => { for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIPPED.has(entry.name)) continue;
    const path = join(dir, entry.name);
    now.push(path);
    if (entry.isDirectory()) walk(path);
  } };
  walk(zone);
  for (const path of now.reverse()) {
    if (!entries.has(path)) rmSync(path, { recursive: true, force: true });
    else if (entries.get(path) !== null && !readFileSync(path).equals(entries.get(path))) writeFileSync(path, entries.get(path));
  }
  for (const [path, content] of entries) {
    if (existsSync(path)) continue;
    if (content === null) mkdirSync(path, { recursive: true });
    else writeFileSync(path, content);
  }
}
function atomic(zones, work) {
  const saved = zones.map(snapshot);
  try { return work(); } catch (error) { for (const one of saved.reverse()) restore(one); throw error; }
}

function releaseOf(systemDir, releaseId) {
  if (!systemDir) fail("--system: give the releases folder outside the project");
  const release = readRelease(systemDir, releaseId);
  const { dir, manifest, hash, version } = release;
  if (manifest.release_id !== releaseId || manifest.version !== version || manifest.sha256 !== hash ||
      manifest.canon_rules_hash !== sha256(readFileSync(join(dir, "standard/canon/rules.json")))) {
    fail("the manifest does not match the content of release " + releaseId);
  }
  return release;
}

function checkPin(project, release) {
  const pin = project.canon;
  if (pin?.release_id !== release.manifest.release_id || pin?.version !== release.version)
    fail("the project pin differs from the requested release: run project.mjs migrate first");
}

/** Writes what the rules ask; an existing file is never touched. Returns the paths created. */
function generate({ root, spec, values, templates }) {
  const created = [];
  for (const entry of spec.generate) {
    const path = join(root, entry.path);
    if (existsSync(path)) continue;
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, render(readFileSync(join(templates, entry.template), "utf8"), values));
    created.push(entry.path);
  }
  return created;
}

function finish({ root, rules, spec, created }) {
  writeMemo({ root, rules });
  const errors = completeCanonErrors({ root, rules });
  try { validateBoundaries(["all"], { root, rules }); } catch (error) { errors.push(...String(error.message).split("\n")); }
  if (errors.length) fail(`the created project fails the canon:\n${errors.join("\n")}`);
  return [`Files created: ${created.length}`, `checked: tree and boundaries; not checked: ${spec.notChecked}`];
}

function copyStandard({ repo, release, shared }) {
  const target = join(repo, "standard");
  if (!existsSync(target)) return copyTree(join(release.dir, "standard"), target).map((rel) => `standard/${rel}`);
  const mine = new Map(listFiles(target).map((rel) => [rel, sha256(readFileSync(join(target, rel)))]));
  const theirs = listFiles(join(release.dir, "standard"));
  const same = theirs.length === mine.size && theirs.every((rel) => mine.get(rel) === sha256(readFileSync(join(release.dir, "standard", rel))));
  if (!same && !shared) fail("standard/ in the project differs from release " + release.manifest.release_id);
  if (!same && shared) fail(`standard/ in the root of the shared repository differs from release ${release.manifest.release_id}`);
  return [];
}

/** Creates a project (or completes an existing one); returns `{ root, project, created, report }`. */
export function createProject({ slug, title, owner, root, shared = false, systemDir, releaseId, rules: override }) {
  if (!root) fail("--root: give the root (a separate repository: its root; shared: the root of the repository with --shared)");
  const release = releaseOf(systemDir, releaseId);
  const raw = override ?? loadRules(join(release.dir, "standard/canon/rules.json"));
  if (!new RegExp(`^${raw.slices.id.slug}$`).test(slug ?? "")) fail(`slug "${slug}": lowercase letters, digits and hyphen, starting with a letter`);
  const base = resolve(root);
  const zones = !shared || !existsSync(base) ? [base] : [join(base, "standard"), join(base, raw.layout.sharedProjects)];
  return atomic(zones, () => build({ slug, title, owner, shared, raw, release, base }));
}

function build({ slug, title, owner, shared, raw, release, base }) {
  const spec = raw.kinds[KIND];
  const sharedDir = join(base, raw.layout.sharedProjects);
  const existing = shared && existsSync(sharedDir) ? readdirSync(sharedDir).find((name) => name.startsWith(`p-${slug}-`) && existsSync(join(sharedDir, name, PROJECT_FILE))) : null;
  const projectRoot = shared ? join(sharedDir, existing ?? `p-${slug}-${randomBytes(3).toString("hex")}`) : base;
  const file = join(projectRoot, PROJECT_FILE);
  let project;
  const created = [];
  if (existsSync(file)) {
    project = JSON.parse(readFileSync(file, "utf8"));
    checkPin(project, release);
    if (project.kind !== KIND) fail(`${projectRoot} already holds a project of another kind (${project.kind})`);
  } else {
    project = { project_id: shared ? projectRoot.split("/").at(-1) : `p-${slug}-${randomBytes(3).toString("hex")}`, title, owner, kind: KIND, canon: { version: release.manifest.version, release_id: release.manifest.release_id } };
    mkdirSync(projectRoot, { recursive: true });
    writeFileSync(file, `${JSON.stringify(project, null, 2)}\n`);
    created.push(PROJECT_FILE);
  }
  created.push(...copyStandard({ repo: shared ? base : projectRoot, release, shared }));
  const values = { title: project.title, project_id: project.project_id, version: release.manifest.version };
  const templates = join(release.dir, "standard/template/project");
  created.push(...generate({ root: projectRoot, spec, values, templates }));
  return { root: projectRoot, project, created, report: finish({ root: projectRoot, rules: raw, spec, created }) };
}

/**
 * Brings a project begun by an earlier release to this one: standard/, the pin, the kind and the generated memo. The
 * project's own files stay as they are; what the new canon finds in them is reported, for the team to put right.
 */
export function migrateProject({ root, systemDir, releaseId, rules: override }) {
  const projectRoot = resolve(root ?? fail("migrate: give the project folder"));
  const file = join(projectRoot, PROJECT_FILE);
  if (!existsSync(file)) fail(`${file}: no project.json; a project is created with project create`);
  const project = JSON.parse(readFileSync(file, "utf8"));
  if (project.kind === "web-server") fail("a web-server project is Hornhoof itself and takes its canon with its own code");
  const release = releaseOf(systemDir, releaseId);
  const raw = override ?? loadRules(join(release.dir, "standard/canon/rules.json"));
  const standard = join(standardRoot(projectRoot), "standard");
  return atomic([standard, projectRoot], () => {
    rmSync(standard, { recursive: true, force: true });
    copyTree(join(release.dir, "standard"), standard);
    const next = { ...project, kind: KIND, canon: { version: release.manifest.version, release_id: release.manifest.release_id } };
    delete next.targets;
    writeFileSync(file, `${JSON.stringify(next, null, 2)}\n`);
    const values = { title: next.title, project_id: next.project_id, version: release.manifest.version };
    generate({ root: projectRoot, spec: raw.kinds[KIND], values, templates: join(release.dir, "standard/template/project") });
    writeMemo({ root: projectRoot, rules: raw });
    const errors = completeCanonErrors({ root: projectRoot, rules: raw });
    try { validateBoundaries(["all"], { root: projectRoot, rules: raw }); } catch (error) { errors.push(...String(error.message).split("\n")); }
    const report = [`migrated to ${release.manifest.release_id}: commit this`, ...(errors.length ? ["the canon finds in the project's own files:", ...errors] : [])];
    return { root: projectRoot, project: next, report };
  });
}

if (process.argv[1] && pathToFileURL(realpathSync(resolve(process.argv[1]))).href === import.meta.url) {
  const argv = process.argv.slice(2);
  const flag = (name) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  try {
    if (!["create", "migrate"].includes(argv[0])) fail("project.mjs create|migrate …");
    const result = argv[0] === "migrate"
      ? migrateProject({ root: flag("--root"), systemDir: flag("--system") ?? process.env.CANON_SYSTEM_DIR, releaseId: flag("--release") })
      : createProject({ slug: flag("--slug"), title: flag("--title") ?? flag("--slug"), owner: flag("--owner") ?? "owner", root: flag("--root"), shared: argv.includes("--shared"), systemDir: flag("--system") ?? process.env.CANON_SYSTEM_DIR, releaseId: flag("--release") });
    console.log(`${result.project.project_id}: ${result.root}`);
    for (const line of result.report) console.log(line);
  } catch (error) { console.error(`project: ${error.message}`); process.exitCode = 1; }
}
