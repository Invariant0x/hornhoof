import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { RELEASE_ID, listFiles, sha256 } from "./canon/launcher.mjs";
import { PROJECT_FILE, loadRules } from "./canon/rules.mjs";
import { approvalStatus, sourceProjects } from "./canon/approval.mjs";
import { validateBoundaries } from "./boundaries.mjs";
import { crossOwnerCopies } from "./quality.mjs";
import { canonErrors } from "./canon.mjs";

// The system check, the code of a release (the launcher in <system>/bin loads it only after the hash of the release matches
// its id). It reads the pin of the project, compares the project's standard/ with the release, runs the checks of the release
// against the tree and writes the evidence into the system, where the project cannot reach: <system>/evidence/<project_id>/.
// Verdicts: pass; fail; refused; trial (an unapproved release run on purpose, never an acceptance); source-diff (the source of
// the canon, named by the system, differs from its release in plain sight; exit code 4, never accepted by --verify). A project declares nothing about itself: the source of the canon is named in <system>/canon/sources.json.
export const STAGES = ["create", "feature", "merge", "release"];
const EXIT = { pass: 0, "source-diff": 4, fail: 1, refused: 1, trial: 3 };
const skippedProducts = new Set(Object.values(loadRules().root).flatMap((entry) => entry.products ?? []));

const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
const skipTree = (rel) => {
  return rel.split("/").some((part) => skippedProducts.has(part));
};
const standardFiles = (dir) => (existsSync(join(dir, "standard")) ? listFiles(dir, skipTree, "standard") : []);

/** The files and the symbolic links of a project tree (what the checks skip is skipped here too); a link is reported, never followed. */
export function treeEntries(root, prefix = "") {
  const files = [];
  const links = [];
  for (const name of readdirSync(join(root, prefix)).sort()) {
    const rel = prefix ? `${prefix}/${name}` : name;
    if (skipTree(rel)) continue;
    const stat = lstatSync(join(root, rel));
    if (stat.isSymbolicLink()) links.push(rel);
    else if (stat.isDirectory()) { const inner = treeEntries(root, rel); files.push(...inner.files); links.push(...inner.links); }
    else files.push(rel);
  }
  return { files, links };
}

/** One line per link: its path, where it leads (inside the project, outside it, or nowhere). A project holds no links. */
export function linkLines(root) {
  const base = realpathSync(root);
  return treeEntries(root).links.map((rel) => {
    const target = readlinkSync(join(root, rel));
    const absolute = isAbsolute(target) ? target : resolve(dirname(join(root, rel)), target);
    let kind = "broken";
    try { const real = realpathSync(absolute); kind = real === base || real.startsWith(`${base}/`) ? "inward" : "outward"; } catch { /* broken */ }
    return `${rel}: symbolic link (${kind}) → ${target}; links are not allowed in a project`;
  });
}

/** The id of a tree: `git write-tree` of the working tree through a temporary index, or the hash of the content without Git. */
export function treeId(root) {
  if (existsSync(join(root, ".git"))) {
    const scratch = mkdtempSync(join(tmpdir(), "canon-index-"));
    try {
      const env = { ...process.env, GIT_INDEX_FILE: join(scratch, "index") };
      const added = spawnSync("git", ["add", "-A"], { cwd: root, env, encoding: "utf8" });
      const tree = added.status === 0 ? spawnSync("git", ["write-tree"], { cwd: root, env, encoding: "utf8" }) : null;
      if (tree?.status === 0) return `git-${tree.stdout.trim()}`;
    } finally { rmSync(scratch, { recursive: true, force: true }); }
  }
  const { files, links } = treeEntries(root);
  const rows = [...files.map((rel) => `${rel}\0${sha256(readFileSync(join(root, rel)))}\n`), ...links.map((rel) => `${rel}\0link:${readlinkSync(join(root, rel))}\n`)].sort();
  return `sha-${sha256(rows.join("")).slice(0, 40)}`;
}

/** Where the copy of standard/ a project answers for lives: its own root, or the root of the shared repository above `projects/<id>`. */
export function standardRoot(root) {
  if (existsSync(join(root, "standard"))) return root;
  const repo = dirname(dirname(root));
  return basename(dirname(root)) === loadRules().layout.sharedProjects && existsSync(join(repo, "standard")) ? repo : root;
}

/** Differences between the project's standard/ and the release's, as lines. */
export function standardDiff(root, releaseDir) {
  const repo = standardRoot(root);
  const mine = new Map(standardFiles(repo).map((rel) => [rel, sha256(readFileSync(join(repo, rel)))]));
  const theirs = new Map(standardFiles(releaseDir).map((rel) => [rel, sha256(readFileSync(join(releaseDir, rel)))]));
  const lines = [];
  for (const [rel, hash] of theirs) {
    if (!mine.has(rel)) lines.push(`${rel}: not in the project (deleted)`);
    else if (mine.get(rel) !== hash) lines.push(`${rel}: differs from the release`);
  }
  for (const rel of mine.keys()) if (!theirs.has(rel)) lines.push(`${rel}: not in the release (extra file)`);
  return lines;
}

function checks(root) {
  const run = (check, fn) => { try { return { check, errors: fn() }; } catch (error) { return { check, errors: String(error.message).split("\n") }; } };
  return [
    run("canon", () => canonErrors({ root })),
    run("shared-code", () => crossOwnerCopies(root)),
    run("boundaries", () => { validateBoundaries(["all"], { root }); return []; }),
  ];
}

/** The tests of the standard on the project tree, as `check all` runs them. Only a caller of the library may replace it. */
function standardTests(root) {
  const tests = standardFiles(root).filter((path) => path.endsWith(".test.mjs"));
  if (!tests.length) return { ok: false, summary: "No standard tests found" };
  const result = spawnSync(process.execPath, ["--test", ...tests], { cwd: root, encoding: "utf8", timeout: 900000 });
  const summary = `${result.stdout}`
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => /^(?:#|ℹ) (?:tests|pass|fail) /.test(line))
    .join(", ");
  return { ok: result.status === 0, summary };
}

function releaseChecks({ root, systemDir, releaseDir, releaseId, hash, testRunner }) {
  const errors = [];
  const at = (message) => errors.push(message);
  let manifest = null;
  try { manifest = readJson(join(releaseDir, "release.json")); } catch { at("release.json: cannot be read"); }
  if (manifest) {
    const version = readFileSync(join(releaseDir, "standard/VERSION"), "utf8").trim();
    if (manifest.release_id !== releaseId) at("release.json: release_id does not match the folder");
    if (manifest.version !== version) at(`release.json: version ${manifest.version} differs from standard/VERSION (${version})`);
    if (manifest.sha256 !== hash) at("release.json: sha256 differs from the recomputed hash of the release");
    if (manifest.canon_rules_hash !== sha256(readFileSync(join(releaseDir, "standard/canon/rules.json")))) at("release.json: canon_rules_hash differs from the hash of the release's standard/canon/rules.json");
    if (manifest.status !== "qa-unapproved") at(`release.json: status "${manifest.status}"; a release is immutable, approval lives only in approvals/`);
    if (manifest.parent !== null && !(typeof manifest.parent === "string" && RELEASE_ID.test(manifest.parent) && existsSync(join(systemDir, "canon/releases", manifest.parent, "release.json")))) at(`release.json: parent ${manifest.parent}: the system has no such release`);
  }
  for (const rel of listFiles(releaseDir, (rel) => rel === "release.json" || rel === "node_modules")) if (!rel.startsWith("standard/")) at(`${rel}: a release holds only standard/ and release.json; extras and exceptions are not allowed`);
  const diff = standardDiff(root, releaseDir);
  if (diff.length) at(`the candidate differs from the project's standard/: ${diff.join("; ")}`);
  const tests = testRunner(root);
  if (!tests.ok) at(`standard tests are red on the release tree: ${tests.summary}`);
  return [{ check: "release", errors }];
}

function validProjectId(id) {
  if (typeof id !== "string" || !id || id.includes("/") || id.includes("\\") || id.includes("..")) return false;
  return new RegExp(loadRules().history.idPattern).test(id);
}

function writeEvidence(systemDir, projectId, record) {
  if (!validProjectId(projectId)) throw new Error(`invalid project_id "${projectId}": writing evidence is forbidden`);
  if (!STAGES.includes(record.stage)) throw new Error(`invalid stage "${record.stage}": writing evidence is forbidden`);
  const evidenceRoot = resolve(systemDir, "evidence");
  const dir = resolve(evidenceRoot, projectId);
  const file = resolve(dir, `${record.tree}-${record.stage}.json`);
  const relDir = relative(evidenceRoot, dir);
  const relFile = relative(evidenceRoot, file);
  if (relDir.startsWith("..") || isAbsolute(relDir) || relFile.startsWith("..") || isAbsolute(relFile)) {
    throw new Error(`evidence path leaves evidence/: ${projectId}`);
  }
  mkdirSync(dir, { recursive: true });
  const tmp = `${file}.${process.pid}.${Date.now()}.${Math.random().toString(16).slice(2, 8)}.tmp`;
  writeFileSync(tmp, `${JSON.stringify(record, null, 2)}\n`);
  renameSync(tmp, file);
  return file;
}

/** One stage against one project: the record that is also written into the evidence. */
export async function runStage({ root, stage, trial = false, systemDir, releaseDir, releaseId, hash, testRunner = standardTests }) {
  const project = readJson(join(root, PROJECT_FILE));
  const pin = project.canon;
  const tree = treeId(root);
  const record = { project_id: project.project_id, tree, release_id: releaseId, stage, at: new Date().toISOString(), results: [], notes: [], verdict: "fail" };
  const refuse = (message) => { record.verdict = "refused"; record.results.push({ check: "system", errors: [message] }); return record; };
  if (!validProjectId(project.project_id)) return refuse(`invalid project_id "${project.project_id}": expected an identifier per rules.json without paths`);
  if (!STAGES.includes(stage)) return refuse(`unknown stage "${stage}" (create, feature, merge, release)`);
  const links = linkLines(root);
  if (links.length) return refuse(links.join("\n"));
  const extra = Object.keys(pin).filter((key) => key !== "version" && key !== "release_id");
  if (extra.length) return refuse(`canon pin: extra field ${extra.map((key) => `"${key}"`).join(", ")}; a project declares neither a role nor exceptions, the system names the canon source (canon/sources.json)`);
  const sources = sourceProjects(systemDir);
  if (sources.errors.length) return refuse(sources.errors.join("\n"));
  if (pin.version !== readFileSync(join(releaseDir, "standard/VERSION"), "utf8").trim()) return refuse(`pin version ${pin.version} does not match the version of release ${releaseId}`);
  const status = approvalStatus(systemDir, releaseId, hash);
  if (status.errors.length) return refuse(status.errors.join("\n"));
  const unapproved = !status.approved;
  if (unapproved && !trial && stage !== "release") return refuse(`no approval of release ${releaseId} in <system>/canon/approvals/; without it a release passes only as qa-unapproved with --trial. A file or link in the project has no force`);
  const source = sources.ids.includes(project.project_id);
  if (stage === "release") {
    record.results = releaseChecks({ root, systemDir, releaseDir, releaseId, hash, testRunner });
    record.verdict = record.results.some((r) => r.errors.length) ? "fail" : "pass";
    return record;
  }
  const diff = standardDiff(root, releaseDir);
  if (diff.length && source) record.notes.push(...diff.map((line) => `canon source: ${line}`));
  else if (diff.length) record.results.push({ check: "standard", errors: diff });
  record.results.push(...(diff.length && !source ? [] : checks(root)));
  if (record.results.some((r) => r.errors.length)) record.verdict = "fail";
  else if (unapproved) record.verdict = "trial";
  else record.verdict = diff.length ? "source-diff" : "pass";
  return record;
}

/** Is this exact tree accepted at this stage by what the system recorded? */
function accepted({ root, stage, systemDir, releaseId, hash }) {
  const sources = sourceProjects(systemDir);
  if (sources.errors.length) return { ok: false, reason: sources.errors.join("; ") };
  const project = readJson(join(root, PROJECT_FILE));
  if (!validProjectId(project.project_id)) return { ok: false, reason: `invalid project_id "${project.project_id}"` };
  if (!STAGES.includes(stage)) return { ok: false, reason: `unknown stage "${stage}"` };
  const status = approvalStatus(systemDir, releaseId, hash);
  if (status.errors.length) return { ok: false, reason: status.errors.join("; ") };
  const tree = treeId(root);
  const file = join(systemDir, "evidence", project.project_id, `${tree}-${stage}.json`);
  if (!existsSync(file)) return { ok: false, reason: `the system has no record for tree ${tree} at stage ${stage}: a new check is needed` };
  const record = readJson(file);
  if (record.release_id !== releaseId || record.tree !== tree || record.project_id !== project.project_id || record.stage !== stage) {
    return { ok: false, reason: "the record belongs to another project, release, stage or tree" };
  }
  const ok = record.verdict === "pass";
  if (standardDiff(root, join(systemDir, "canon/releases", releaseId)).length)
    return { ok: false, reason: "the project's standard/ differs from the release" };
  if (!ok) return { ok: false, reason: `not accepted: verdict ${record.verdict}` };
  if (!status.approved) return { ok: false, reason: `release ${releaseId} is not approved in <system>/canon/approvals/` };
  return { ok: true, reason: `accepted: ${record.verdict}` };
}

/** The entry of the launcher: `--stage <s> [--trial] [--verify] [--print-tree]`. Returns the exit code. */
export async function main({ argv, root, systemDir, releaseDir, releaseId, hash }) {
  let stage = "feature";
  const stageIdx = argv.indexOf("--stage");
  if (stageIdx >= 0) {
    const val = argv[stageIdx + 1];
    if (!val || val.startsWith("-")) {
      console.error("canon-check: the --stage flag needs a stage name (create, feature, merge, release)");
      return 2;
    }
    stage = val;
  }
  if (argv.includes("--print-tree")) { console.log(JSON.stringify({ tree: treeId(root) })); return 0; }
  if (argv.includes("--verify")) {
    const result = accepted({ root, stage, systemDir, releaseId, hash });
    console.log(`canon-check: ${result.reason}`);
    return result.ok && !argv.includes("--trial") ? 0 : 1;
  }
  const record = await runStage({ root, stage, trial: argv.includes("--trial"), systemDir, releaseDir, releaseId, hash });
  const canRecord = validProjectId(record.project_id) && STAGES.includes(record.stage);
  const file = canRecord ? writeEvidence(systemDir, record.project_id, record) : "(not written: invalid project_id or stage)";
  for (const note of record.notes) console.log(`canon-check: ${note}`);
  for (const result of record.results) for (const line of result.errors) console.error(`canon-check: ${result.check}: ${line}`);
  console.log(`canon-check: ${stage} · ${releaseId} · ${record.verdict} · record ${file}`);
  return canRecord ? EXIT[record.verdict] : 2;
}
