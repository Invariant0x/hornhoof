import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { completeCanonErrors } from "./canon.mjs";
import { PROJECT_FILE, loadRules, rulesFor } from "./canon/rules.mjs";
import { listFiles, readRelease, sha256 } from "./canon/launcher.mjs";
import { writeMemo } from "./memo.mjs";
import { standardRoot } from "./canon-check.mjs";

// The generator of projects. Everything it creates comes from standard/canon/rules.json (kinds.<kind>.generate: path, template,
// role, target) and the templates in standard/template/project/; the kinds and their nodes are not listed here. A project is
// the rules plus a project.json: project_id (permanent), title, owner, kind, targets and the pin of the release of the canon.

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
    fail("the project pin differs from the requested release, a separate migration is required");
}

/** Writes what the rules ask for the given targets; an existing file is never touched. Returns the paths created. */
function generate({ root, spec, values, targets, only = null, templates }) {
  const created = [];
  for (const entry of spec.generate) {
    if (entry.target !== undefined ? !targets.includes(entry.target) : only !== null) continue;
    if (only !== null && entry.target !== only) continue;
    const path = join(root, entry.path);
    if (existsSync(path)) continue;
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, render(readFileSync(join(templates, entry.template), "utf8"), values));
    created.push(entry.path);
  }
  return created;
}

function finish({ root, rules, spec, created, kind }) {
  writeMemo({ root, rules });
  const errors = completeCanonErrors({ root, rules });
  if (kind !== "no-code") try { validateBoundaries(["all"], { root, rules }); } catch (error) { errors.push(...String(error.message).split("\n")); }
  if (errors.length) fail(`the created project fails the canon:\n${errors.join("\n")}`);
  const engine = rulesFor(root, { rules }).deps.engineCore;
  return [`Files created: ${created.length}`, `checked: tree and boundaries; not checked: ${spec.notChecked}`, ...(engine ? [`limit of the check: ${engine.boundary}`] : [])];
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

/** Creates a project (or completes an existing one of the same kind); returns `{ root, project, created, report }`. */
export function createProject({ kind, slug, title, owner, targets = [], root, shared = false, systemDir, releaseId, rules: override }) {
  if (!root) fail("--root: give the root (a separate repository: its root; shared: the root of the repository with --shared)");
  const release = releaseOf(systemDir, releaseId);
  const raw = override ?? loadRules(join(release.dir, "standard/canon/rules.json"));
  const spec = raw.kinds[kind] ?? fail(`unknown kind "${kind}" (kinds: ${Object.keys(raw.kinds).filter((name) => raw.kinds[name].generate.length).join(", ")})`);
  if (!spec.generate.length) fail(`the generator does not create kind "${kind}"`);
  if (!new RegExp(`^${raw.slices.id.slug}$`).test(slug ?? "")) fail(`slug "${slug}": lowercase letters, digits and hyphen, starting with a letter`);
  for (const target of targets) if (!spec.targets.includes(target)) fail(`target "${target}" is not part of kind ${kind} (allowed: ${spec.targets.join(", ") || "none"})`);
  if (spec.targets.length && !targets.length) fail(`kind ${kind}: at least one target is required (${spec.targets.join(", ")})`);
  if (!spec.targets.length && targets.length) fail(`kind ${kind} has no targets`);
  const base = resolve(root);
  const zones = !shared || !existsSync(base) ? [base] : [join(base, "standard"), join(base, raw.layout.sharedProjects)];
  return atomic(zones, () => build({ kind, slug, title, owner, targets, shared, raw, spec, release, base }));
}

function build({ kind, slug, title, owner, targets, shared, raw, spec, release, base }) {
  const sharedDir = join(base, raw.layout.sharedProjects);
  const existing = shared && existsSync(sharedDir) ? readdirSync(sharedDir).find((name) => name.startsWith(`p-${slug}-`) && existsSync(join(sharedDir, name, PROJECT_FILE))) : null;
  const projectRoot = shared ? join(sharedDir, existing ?? `p-${slug}-${randomBytes(3).toString("hex")}`) : base;
  const file = join(projectRoot, PROJECT_FILE);
  let project;
  const created = [];
  if (existsSync(file)) {
    project = JSON.parse(readFileSync(file, "utf8"));
    checkPin(project, release);
    if (project.kind !== kind) fail(`${projectRoot} already holds a project of another kind (${project.kind})`);
  } else {
    project = { project_id: shared ? projectRoot.split("/").at(-1) : `p-${slug}-${randomBytes(3).toString("hex")}`, title, owner, kind, targets: [], canon: { version: release.manifest.version, release_id: release.manifest.release_id } };
    mkdirSync(projectRoot, { recursive: true });
    created.push(PROJECT_FILE);
  }
  const added = targets.filter((target) => !project.targets.includes(target));
  project.targets = [...project.targets, ...added];
  writeFileSync(file, `${JSON.stringify(project, null, 2)}\n`);
  created.push(...copyStandard({ repo: shared ? base : projectRoot, release, shared }));
  const values = { title: project.title, slug, project_id: project.project_id, kind, kindTitle: spec.title, version: release.manifest.version };
  const templates = join(release.dir, "standard/template/project");
  created.push(...generate({ root: projectRoot, spec, values, targets: project.targets, templates }));
  const rules = raw;
  const report = finish({ root: projectRoot, rules, spec, created, kind });
  return { root: projectRoot, project, created: created.filter((rel) => rel !== PROJECT_FILE || added.length || !existsSync(file)).filter((rel) => created.includes(rel)), report };
}

/** Adds a target to an existing project: only the nodes of that target are created. */
export function addTarget({ root, target, rules: override, systemDir = process.env.CANON_SYSTEM_DIR, releaseId }) {
  const file = join(resolve(root ?? fail("--root: give the project root")), PROJECT_FILE);
  if (!existsSync(file)) fail(`${file}: no project.json; a project is created with project create`);
  const project = JSON.parse(readFileSync(file, "utf8"));
  const release = releaseOf(systemDir, releaseId ?? project.canon?.release_id);
  checkPin(project, release);
  const repo = standardRoot(resolve(root));
  if (!existsSync(join(repo, "standard"))) fail("standard/ is missing, release files are required");
  copyStandard({ repo, release, shared: repo !== resolve(root) });
  const raw = override ?? loadRules(join(release.dir, "standard/canon/rules.json"));
  const templates = join(release.dir, "standard/template/project");
  return atomic([resolve(root)], () => addTargetNow({ root, target, file, project, raw, templates }));
}

function addTargetNow({ root, target, file, project, raw, templates }) {
  const spec = raw.kinds[project.kind] ?? fail(`unknown kind "${project.kind}"`);
  if (!spec.targets.includes(target)) fail(`target "${target}" is not part of kind ${project.kind} (allowed: ${spec.targets.join(", ") || "none"})`);
  if (project.targets.includes(target)) return { root: resolve(root), project, created: [], report: [`target ${target} already exists: nothing created`] };
  project.targets = [...project.targets, target];
  writeFileSync(file, `${JSON.stringify(project, null, 2)}\n`);
  const values = { title: project.title, slug: project.project_id.replace(/^p-(.*)-[0-9a-f]{6}$/, "$1"), project_id: project.project_id, kind: project.kind, kindTitle: spec.title, version: project.canon.version };
  const created = generate({ root: resolve(root), spec, values, targets: project.targets, only: target, templates });
  const report = finish({ root: resolve(root), rules: raw, spec, created, kind: project.kind });
  return { root: resolve(root), project, created, report };
}

if (process.argv[1] && pathToFileURL(realpathSync(resolve(process.argv[1]))).href === import.meta.url) {
  const argv = process.argv.slice(2);
  const flag = (name) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  try {
    const action = argv[0];
    const result = action === "create"
      ? createProject({ kind: flag("--kind"), slug: flag("--slug"), title: flag("--title") ?? flag("--slug"), owner: flag("--owner") ?? "owner", targets: (flag("--targets") ?? "").split(",").filter(Boolean), root: flag("--root"), shared: argv.includes("--shared"), systemDir: flag("--system") ?? process.env.CANON_SYSTEM_DIR, releaseId: flag("--release") })
      : action === "add-target" ? addTarget({ root: flag("--root"), target: argv[1], systemDir: flag("--system"), releaseId: flag("--release") })
        : fail("project.mjs create|add-target …");
    console.log(`${result.project.project_id}: ${result.root}`);
    for (const line of result.report) console.log(line);
  } catch (error) { console.error(`project: ${error.message}`); process.exitCode = 1; }
}
