import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { spawnSync } from "node:child_process";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { canonErrors } from "./canon.mjs";
import { loadRules } from "./canon/rules.mjs";
import { buildRelease } from "./release.mjs";
import { auditSkillCanonAlignment } from "./skill-canon-audit.mjs";

// One generator of projects, driven by standard/canon/rules.json: any language, a screen only where people need one.

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const generator = await import("./project.mjs").catch(() => ({}));
const createProject = (options) => generator.createProject({ ...world, ...options });
const sha = (data) => createHash("sha256").update(data).digest("hex");

const world = { systemDir: "", releaseId: "" };
let base;
before(() => {
  base = mkdtempSync(join(tmpdir(), "project-gen-"));
  world.systemDir = join(base, "system");
  const built = buildRelease({ sourceRoot: REPO, systemDir: world.systemDir, toolchain: join(REPO, "node_modules") });
  world.releaseId = built.release_id;
  world.version = built.version;
});
after(() => {
  spawnSync("chmod", ["-R", "u+w", base]);
  rmSync(base, { recursive: true, force: true });
});
const fresh = (name) => join(base, `${name}-${Math.random().toString(16).slice(2, 8)}`);

function walk(dir, prefix = "") {
  const files = [];
  const dirs = [];
  for (const entry of readdirSync(join(dir, prefix), { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
    if (entry.isDirectory()) { dirs.push(rel); const inner = walk(dir, rel); files.push(...inner.files); dirs.push(...inner.dirs); }
    else files.push(rel);
  }
  return { files: files.sort(), dirs: dirs.sort() };
}
const hashes = (dir) => Object.fromEntries(walk(dir).files.map((rel) => [rel, sha(readFileSync(join(dir, rel)))]));
const projectOf = (root) => JSON.parse(readFileSync(join(root, "project.json"), "utf8"));
const canonCheck = (root, ...flags) => canonStage("create", root, ...flags);
const canonStage = (stage, root, ...flags) => {
  const result = spawnSync(process.execPath, [join(world.systemDir, "bin/canon-check.mjs"), root, "--stage", stage, "--system", world.systemDir, ...flags], { encoding: "utf8", timeout: 120000 });
  return { code: result.status, out: `${result.stdout}${result.stderr}` };
};
const noEmpty = (root) => {
  const { files, dirs } = walk(root);
  for (const rel of files) assert.ok(statSync(join(root, rel)).size > 0, `empty file ${rel}`);
  for (const rel of dirs) assert.ok(readdirSync(join(root, rel)).length > 0, `empty folder ${rel}`);
};

const put = (root, rel, text) => { mkdirSync(dirname(join(root, rel)), { recursive: true }); writeFileSync(join(root, rel), text); };
const made = (name, extra = {}) => { const root = fresh(name); createProject({ slug: "notes", title: "Notes", owner: "o", root, ...extra }); return root; };
const both = (root) => {
  const errors = [...canonErrors({ root })];
  try { validateBoundaries(["all"], { root }); } catch (error) { errors.push(...String(error.message).split("\n")); }
  return errors.join("\n");
};
const slice = (root, name, files) => {
  put(root, `src/slices/shared/${name}/feature.json`, JSON.stringify({ id: `shared/${name}`, title: name, acceptance: ["It works."] }));
  for (const [rel, text] of Object.entries(files)) put(root, `src/slices/shared/${name}/${rel}`, text);
};

test("a project is created without code or screen, canonical, and passes canon-check create as a trial", () => {
  const root = fresh("plain");
  const one = createProject({ slug: "notes", title: "Project", owner: "owner-1", root });
  const project = projectOf(root);
  assert.match(project.project_id, /^p-notes-[0-9a-f]{6}$/);
  assert.deepEqual(Object.keys(project).sort(), ["canon", "kind", "owner", "project_id", "title"]);
  assert.deepEqual({ kind: project.kind, canon: project.canon }, { kind: "project", canon: { version: world.version, release_id: world.releaseId } });
  assert.equal(both(root), "");
  noEmpty(root);
  for (const rel of ["src", "stack", "decisions", "runs"]) assert.ok(!existsSync(join(root, rel)), `extra ${rel}`);
  assert.match(one.report.join("\n"), /checked: tree and boundaries; not checked: /);
  const agents = readFileSync(join(root, "AGENTS.md"), "utf8");
  for (const part of [/a screen only where people need one/, /decisions\/<id>\.md/, /runs\/<id>\/README\.md/, /runs\/<id>\/artifacts\.json/, /node standard\/history\.mjs index \. --write/]) assert.match(agents, part);
  const trial = canonCheck(root, "--trial");
  assert.equal(trial.code, 3, trial.out);
  const refused = canonCheck(root);
  assert.equal(refused.code, 1, refused.out);
  assert.match(refused.out, /no approval of release/);
});

// A contract, a command and a service without a screen; then each reaches into its neighbour.
const LANGUAGES = [
  { name: "Solidity", root: { "foundry.toml": "[profile.default]\nsrc = 'src'\n" }, contract: ["contract/ILedger.sol", "interface ILedger { function total() external view returns (uint); }\n"],
    logic: ["logic/Vault.sol", "contract Vault { uint public total; }\n"], test: ["tests/Vault.t.sol", "contract VaultTest {}\n"],
    reach: (to) => `import "../../ledger/${to}";\n` },
  { name: "Go", root: { "go.mod": "module demo\n" }, contract: ["contract/ledger.go", "package contract\n\ntype Ledger interface{ Total() int }\n"],
    logic: ["logic/vault.go", "package logic\n\nfunc Total() int { return 0 }\n"], test: ["tests/vault_test.go", "package tests\n"],
    reach: (to) => `import _ "demo/src/slices/shared/ledger/${to}"\n` },
  { name: "Node", root: { "package.json": "{\"type\": \"module\"}\n" }, contract: ["contract/ledger.js", "export const unit = \"cent\";\n"],
    logic: ["logic/vault.js", "export const total = () => 0;\n"], test: ["tests/vault.test.js", "import assert from \"node:assert\";\nimport { total } from \"../logic/vault.js\";\nassert.equal(total(), 0);\n"],
    reach: (to) => `import "../../ledger/${to}";\n` },
];

for (const language of LANGUAGES) {
  test(`${language.name} without a screen is handed in; reaching into a neighbour is refused, its contract is not`, () => {
    const root = made(language.name);
    for (const [rel, text] of Object.entries(language.root)) put(root, rel, text);
    const files = Object.fromEntries([language.contract, language.logic, language.test]);
    slice(root, "ledger", files);
    slice(root, "vault", files);
    assert.equal(both(root), "");
    const checked = canonStage("feature", root, "--trial");
    assert.equal(checked.code, 3, checked.out);
    const [rel, text] = language.logic;
    const own = `src/slices/shared/vault/${rel}`;
    put(root, own, `${text}${language.reach(language.contract[0])}`);
    assert.equal(both(root), "", "the neighbour's contract is open");
    put(root, own, `${text}${language.reach(language.logic[0])}`);
    assert.match(both(root), /ledger\b.*logic|internals shared\/ledger/);
    const refused = canonStage("feature", root, "--trial");
    assert.equal(refused.code, 1, refused.out);
  });
}

test("a Node program without a screen reads a file through src/platform; a slice may not take fs itself", () => {
  const root = made("program");
  put(root, "package.json", '{"type": "module"}\n');
  put(root, "prices.txt", "2\n3\n");
  put(root, "src/platform/files.js", 'import { readFileSync } from "node:fs";\nexport const lines = (path) => readFileSync(path, "utf8").trim().split("\\n");\n');
  put(root, "src/app/cli/main.js", 'import { lines } from "../../platform/files.js";\nimport { total } from "../../slices/shared/price/logic/total.js";\nconsole.log(total(lines(process.argv[2])));\n');
  slice(root, "price", { "logic/total.js": "export const total = (lines) => lines.reduce((sum, line) => sum + Number(line), 0);\n", "logic/total.test.js": "export const checked = true;\n" });
  assert.equal(spawnSync(process.execPath, ["src/app/cli/main.js", "prices.txt"], { cwd: root, encoding: "utf8" }).stdout, "5\n");
  assert.equal(canonStage("feature", root, "--trial").code, 3, canonStage("feature", root, "--trial").out);
  put(root, "src/slices/shared/price/logic/own.js", 'import { readFileSync } from "node:fs";\nexport const own = readFileSync;\n');
  assert.match(both(root), /price\/logic\/own\.js/);
});

test("the neighbour check counts only paths that exist, and keeps the directions apart", () => {
  const root = made("sides");
  const at = (scope, name, files) => {
    put(root, `src/slices/${scope}/${name}/feature.json`, JSON.stringify({ id: `${scope}/${name}`, title: name, acceptance: ["It works."] }));
    for (const [rel, text] of Object.entries(files)) put(root, `src/slices/${scope}/${name}/${rel}`, text);
  };
  at("directions/shop", "cart", { "contract/a.sol": "// a\n" });
  at("shared", "vault", { "logic/b.py": "# ../../ledger/logic/gone.py and ../ledger are only words\n", "tests/b.py": "assert True\n" });
  assert.equal(both(root), "");
  put(root, "src/slices/shared/vault/logic/c.sol", 'import "../../../directions/shop/cart/contract/a.sol";\n');
  assert.match(both(root), /vault\/logic\/c\.sol:1: .*forbidden dependency between scopes shared\/vault → directions\/shop\/cart/);
});

test("in a language the check does not read, the refusal names file, line and path, a comment like any line", () => {
  const root = made("comment");
  const files = { "logic/a.py": "def total():\n    return 0\n", "tests/a.py": "assert True\n" };
  slice(root, "ledger", files);
  slice(root, "vault", { ...files, "logic/b.py": "# like ../../ledger/logic/a.py.\n" });
  assert.match(both(root), /src\/slices\/shared\/vault\/logic\/b\.py:1: a path into slice shared\/ledger outside its contract\/: \.\.\/\.\.\/ledger\/logic\/a\.py/);
});

test("any file in the root and any client folder pass; what git ignores is outside; folders and secrets are kept", () => {
  const root = made("open");
  spawnSync("git", ["init", "-q"], { cwd: root });
  put(root, "go.mod", "module demo\n");
  put(root, ".env", "KEY=1\n");
  put(root, ".gitignore", ".env\n/out/\n__pycache__/\n");
  put(root, "out/Vault.json", "{}\n");
  put(root, ".github/workflows/test.yml", "on: push\n");
  put(root, ".cargo/config.toml", "[build]\n");
  slice(root, "vault", { "ui/cli/help.txt": "usage\n", "ui/shared/words.txt": "words\n", "logic/a.py": "x = 1\n", "logic/__pycache__/a.pyc": "../../ledger/logic\n", "tests/a.py": "assert True\n" });
  assert.equal(both(root), "");
  put(root, "secrets.pem", "key\n");
  assert.match(both(root), /secrets\.pem: a secret/);
  rmSync(join(root, "secrets.pem"));
  put(root, "lib/x.sol", "contract X {}\n");
  assert.match(both(root), /lib: not in the root list/);
  rmSync(join(root, "lib"), { recursive: true });
  slice(root, "planned", {});
  assert.equal(both(root), "", "a slice of only its passport waits for nothing");
  slice(root, "built", { "logic/a.sol": "contract A {}\n" });
  assert.match(both(root), /shared\/built: the slice has no test/);
  put(root, "src/slices/shared/built/logic/a.t.sol", "contract ATest {}\n");
  assert.equal(both(root), "", "a test by the language's custom counts");
  for (const [rel, text] of [["logic/CartTests.swift", "// t\n"], ["logic/CartTest.kt", "// t\n"], ["logic/a.rs", "pub fn a() {}\n#[cfg(test)]\nmod tests {}\n"]]) {
    slice(root, "other", { [rel]: text });
    assert.equal(both(root), "", rel);
    rmSync(join(root, "src/slices/shared/other"), { recursive: true });
  }
  put(root, ".aws/credentials", "key\n");
  assert.match(both(root), /\.aws\/credentials: a secret/);
});

test("the same generation twice changes nothing: the tree of hashes is equal and the project_id stays", () => {
  const root = made("again");
  const before = hashes(root);
  const again = createProject({ slug: "notes", title: "Notes", owner: "o", root });
  assert.deepEqual(hashes(root), before);
  assert.deepEqual(again.created, []);
});

test("bad requests are refused: a bad slug, a missing root, a release that is not in the system", () => {
  const ok = { slug: "notes", title: "Notes", owner: "o" };
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), slug: "Notes_1" }), /slug/);
  assert.throws(() => createProject({ ...ok, root: undefined }), /--root/);
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), releaseId: "1.0-000000000000" }), /the system has no such release/);
});

test("a shared repository: projects/<project_id>/ for each project and one standard/ at the root equal to the release", () => {
  const repo = fresh("shared");
  const one = createProject({ slug: "notes", title: "Notes", owner: "o", root: repo, shared: true });
  const two = createProject({ slug: "tool", title: "Tool", owner: "o", root: repo, shared: true });
  assert.notEqual(one.root, two.root);
  for (const project of [one, two]) {
    assert.equal(project.root, join(repo, "projects", projectOf(project.root).project_id));
    assert.ok(!existsSync(join(project.root, "standard")), "no copy of standard/ inside a project of a shared repository");
    assert.deepEqual(canonErrors({ root: project.root }), []);
    assert.equal(canonCheck(project.root, "--trial").code, 3, canonCheck(project.root, "--trial").out);
  }
  assert.equal(readdirSync(join(repo, "projects")).length, 2);
  // The copy at the root is compared with the release, for every project below.
  const version = join(repo, "standard/VERSION");
  chmodSync(version, 0o644);
  writeFileSync(version, "9.9\n");
  const result = canonCheck(one.root, "--trial");
  assert.equal(result.code, 1, result.out);
  assert.match(result.out, /standard\/VERSION: differs from the release/);
  assert.throws(() => createProject({ slug: "other", title: "Other", owner: "o", root: repo, shared: true }), /standard\/ in the root of the shared repository differs from release/);
});

test("in a shared repository a project is found by its exact name, not by the start of another's", () => {
  const repo = fresh("names");
  createProject({ slug: "app-two", title: "Two", owner: "o", root: repo, shared: true });
  const app = createProject({ slug: "app", title: "App", owner: "o", root: repo, shared: true });
  assert.match(projectOf(app.root).project_id, /^p-app-[0-9a-f]{6}$/);
  assert.equal(readdirSync(join(repo, "projects")).length, 2);
});

test("Finder's .DS_Store is no part of the tree, wherever it lies", () => {
  const root = fresh("finder");
  createProject({ slug: "notes", title: "Project", owner: "o", root });
  for (const rel of ["src/.DS_Store", "src/slices/.DS_Store", "src/slices/shared/.DS_Store", "src/slices/shared/note/.DS_Store"]) {
    mkdirSync(join(root, rel, ".."), { recursive: true });
    writeFileSync(join(root, rel), "x");
  }
  writeFileSync(join(root, "src/slices/shared/note/feature.json"), '{ "id": "shared/note" }\n');
  mkdirSync(join(root, "src/slices/shared/note/tests"), { recursive: true });
  writeFileSync(join(root, "src/slices/shared/note/tests/note.py"), "assert True\n");
  assert.doesNotMatch(both(root), /DS_Store/);
});

test("only a file is Finder's .DS_Store: a folder of that name hides nothing from the checks", () => {
  for (const rel of ["src/.DS_Store", "src/slices/.DS_Store", "src/slices/shared/note/.DS_Store"]) {
    const root = fresh("finder-dir");
    createProject({ slug: "notes", title: "Project", owner: "o", root });
    put(root, "src/slices/shared/note/feature.json", '{ "id": "shared/note" }\n');
    put(root, "src/slices/shared/note/tests/note.py", "assert True\n");
    put(root, `${rel}/code.py`, "x = 1\n");
    assert.match(both(root), /DS_Store/, rel);
    rmSync(root, { recursive: true, force: true });
  }
});

const treeBytes = (root) => {
  const out = {};
  const walk = (dir) => { for (const e of readdirSync(dir, { withFileTypes: true })) { const p = join(dir, e.name); if (e.isDirectory()) { out[`${relative(root, p)}/`] = 1; walk(p); } else out[relative(root, p)] = readFileSync(p, "utf8"); } };
  if (existsSync(root)) walk(root);
  return out;
};

test("a refused creation leaves the root byte for byte as it was", () => {
  const broken = structuredClone(loadRules());
  broken.kinds.project.generate.push({ path: "src/app/web/extra.md", template: "common/README.md", role: "breaks links" });
  for (const shared of [false, true]) {
    const root = fresh(shared ? "refuse-shared" : "refuse");
    mkdirSync(root); writeFileSync(join(root, "KEEP.txt"), "mine\n");
    const before = treeBytes(root);
    assert.throws(() => createProject({ slug: "notes", title: "N", owner: "o", root, shared, rules: broken }), /fails the canon/);
    assert.deepEqual(treeBytes(root), before, "after a refusal nothing is left");
  }
});

// The checks of boundaries read TypeScript. A release names the version of `typescript` it was made with (release.json: toolchain) and the
// launcher refuses a release whose toolchain has no such package: a project is never checked with a rule skipped.
test("typescript missing or of another version in the toolchain of the release: the launcher refuses, never a silent pass", () => {
  const systemDir = join(base, "system-no-ts");
  const bare = buildRelease({ sourceRoot: REPO, systemDir, toolchain: join(base, "nowhere") });
  const root = fresh("no-ts");
  createProject({ slug: "field", title: "F", owner: "o", root });
  const project = JSON.parse(readFileSync(join(root, "project.json"), "utf8"));
  project.canon = { version: bare.version, release_id: bare.release_id };
  writeFileSync(join(root, "project.json"), JSON.stringify(project));
  const run = (dir) => spawnSync(process.execPath, [join(dir, "bin/canon-check.mjs"), root, "--stage", "create", "--trial", "--system", dir], { encoding: "utf8", timeout: 120000 });
  const missing = run(systemDir);
  assert.equal(missing.status, 2, `${missing.stdout}${missing.stderr}`);
  assert.match(missing.stderr, /typescript not found in the release/);
  // The version in release.json must be the one found.
  const other = join(base, "other-ts");
  mkdirSync(join(other, "typescript"), { recursive: true });
  writeFileSync(join(other, "typescript/package.json"), JSON.stringify({ name: "typescript", version: "0.0.1" }));
  const system2 = join(base, "system-other-ts");
  const built = buildRelease({ sourceRoot: REPO, systemDir: system2, toolchain: join(REPO, "node_modules") });
  const manifestFile = join(system2, "canon/releases", built.release_id, "release.json");
  chmodSync(manifestFile, 0o644);
  const manifest = JSON.parse(readFileSync(manifestFile, "utf8"));
  manifest.toolchain.typescript = "0.0.1";
  writeFileSync(manifestFile, JSON.stringify(manifest));
  project.canon = { version: built.version, release_id: built.release_id };
  writeFileSync(join(root, "project.json"), JSON.stringify(project));
  const wrong = run(system2);
  assert.equal(wrong.status, 2, `${wrong.stdout}${wrong.stderr}`);
  assert.match(wrong.stderr, /typescript version in the release/);
});

// The slices must not form a cycle: an edge is an import of another slice's public entry. Imports of contract/ are data.
function ring(edges, kind = "entry") {
  const root = made("cycle");
  for (const name of new Set(edges.flat())) {
    const to = edges.filter(([from]) => from === name).map(([, target]) => target);
    const spec = (target) => kind === "entry" ? `import { n as ${target} } from "../../../${target}/ui/web/index";\nvoid ${target};\n` : `import type { N as ${target} } from "../../../${target}/contract/n";\nexport type { ${target} };\n`;
    slice(root, name, { "ui/web/view.ts": `${to.map(spec).join("")}export const v = 1;\n`, "ui/web/index.ts": "export const n = 1;\n", "contract/n.ts": "export type N = number;\n", "tests/n.test.ts": "export const ok = true;\n" });
  }
  return root;
}

test("slice cycles: two slices importing each other's public entry, and a ring of three, are errors; a chain and contracts are not", () => {
  assert.match(both(ring([["a", "b"], ["b", "a"]])), /slice cycle \(public entries and operation calls\): .*a.*b.*a/);
  assert.match(both(ring([["a", "b"], ["b", "c"], ["c", "a"]])), /shared\/a → shared\/b → shared\/c → shared\/a/);
  assert.equal(both(ring([["a", "b"], ["b", "c"]])), "");
  assert.equal(both(ring([["a", "b"], ["b", "a"]], "contract")), "");
});

test("slice cycles: the slices of Hornhoof itself form no cycle", () => {
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: REPO }));
});

test("fresh projects start with empty frozen.json and pass canon-skill", () => {
  const root = made("iso");
  assert.deepEqual(JSON.parse(readFileSync(join(root, "standard/frozen.json"), "utf8")).entries, []);
  assert.equal(auditSkillCanonAlignment(root).ok, true);
});

test("a private tree cannot claim the release while changing its standard or keeping a different pin", () => {
  const root = fresh("pin");
  const spec = { root, title: "P", slug: "pin", owner: "captain" };
  createProject(spec);
  const entry = join(root, "standard/tree.mjs");
  const original = readFileSync(entry, "utf8");
  writeFileSync(entry, original + "\n");
  const before = hashes(root);
  assert.throws(() => createProject(spec), /standard.*release/);
  assert.deepEqual(hashes(root), before);
  writeFileSync(entry, original);
  const project = projectOf(root);
  project.canon.release_id = "1.0-000000000000";
  writeFileSync(join(root, "project.json"), JSON.stringify(project));
  assert.throws(() => createProject(spec), /pin|release/i);
});

// What the image lays out for the agents (stack/canon/pack.mjs): the current release and nothing older.
test("a project of an earlier release is told to migrate, and migrate replaces standard/, pin and kind and leaves its files", () => {
  const root = made("older");
  put(root, "src/app/cli/main.py", "print('mine')\n");
  const version = join(root, "standard/VERSION");
  chmodSync(version, 0o644);
  writeFileSync(version, "2.0\n");
  put(root, "standard/old.mjs", "export const old = true;\n");
  put(root, "project.json", JSON.stringify({ ...projectOf(root), kind: "command", targets: ["cli"], canon: { version: "2.0", release_id: "2.0-000000000000" } }));
  const refused = canonCheck(root, "--trial");
  assert.equal(refused.code, 2, refused.out);
  assert.match(refused.out, /no such release; bring the project to the current one: node .*project\.mjs migrate /);
  const mine = readFileSync(join(root, "src/app/cli/main.py"), "utf8");
  const moved = generator.migrateProject({ ...world, root });
  assert.deepEqual(moved.report, [`migrated to ${world.releaseId}: commit this`]);
  assert.deepEqual([projectOf(root).kind, projectOf(root).targets, projectOf(root).canon.release_id], ["project", undefined, world.releaseId]);
  assert.ok(!existsSync(join(root, "standard/old.mjs")));
  assert.equal(readFileSync(join(root, "src/app/cli/main.py"), "utf8"), mine);
  assert.equal(canonCheck(root, "--trial").code, 3, canonCheck(root, "--trial").out);
});

test("a migration that cannot be finished leaves the project byte for byte", () => {
  const root = made("stuck");
  put(root, "AGENTS.md", "no marks\n");
  put(root, "standard/old.mjs", "export const old = true;\n");
  const before = treeBytes(root);
  assert.throws(() => generator.migrateProject({ ...world, root }), /marks/);
  assert.deepEqual(treeBytes(root), before);
});

test("the generator refuses a changed release before writing even the first file", () => {
  const systemDir = fresh("bad-release");
  const release = buildRelease({ sourceRoot: REPO, systemDir });
  const file = join(release.dir, "standard/tree.mjs");
  chmodSync(file, 0o644);
  writeFileSync(file, "export const fake = true;\n");
  const root = fresh("no-creation");
  assert.throws(() => createProject({ slug: "plain", title: "Name", owner: "a",
    root, systemDir, releaseId: release.release_id }), /release.*chang|hash/);
  assert.equal(existsSync(root), false);
});

test("an ID issued earlier survives migration; Hornhoof itself is not migrated", () => {
  const root = made("moved");
  const previous = { ...projectOf(root), project_id: "p-older-name", canon: { version: "2.0", release_id: "2.0-000000000000" } };
  put(root, "project.json", JSON.stringify(previous));
  const migrate = () => generator.migrateProject({ root, systemDir: world.systemDir, releaseId: world.releaseId });
  // A rule of the new canon reaches the AGENTS.md of a project begun before it.
  const agents = join(root, "AGENTS.md");
  writeFileSync(agents, readFileSync(agents, "utf8").replace(/<!-- canon:begin -->[\s\S]*<!-- canon:end -->/, "<!-- canon:begin -->\n<!-- canon:end -->"));
  assert.equal(migrate().project.project_id, previous.project_id);
  assert.match(readFileSync(agents, "utf8"), /check only your own slice/);
  assert.equal(both(root), "");
  put(root, "project.json", JSON.stringify({ ...previous, kind: "web-server", targets: ["web", "server"] }));
  assert.throws(migrate, /web-server/);
  put(root, "project.json", JSON.stringify({ ...previous, project_id: "Older Name" }));
  assert.match(both(root), /project_id/);
});

test("web dependencies and public aliases remain scoped to declared targets", () => {
  const root=made("web-paths");
  const slice = id => put(root, "src/slices/"+id+"/feature.json", JSON.stringify({id,title:id,acceptance:["works"]}));
  slice("shared/tester");
  slice("shared/other");
  slice("directions/sea/ship");
  put(root,"src/app/web/package.json",JSON.stringify({dependencies:{react:"19"}}));
  put(root,"src/app/web/tsconfig.json",JSON.stringify({compilerOptions:{paths:{"@platform/web/*":["../../platform/web/*"],"@slices/*":["../../slices/*"]}}}));
  put(root,"src/app/web/vite.config.ts",'const dir = new URL("../../slices", import.meta.url);');
  put(root,"src/platform/web/styles/base.css","body { display: grid }");
  put(root,"src/platform/web/x.ts","export const x = 1;");
  put(root,"src/slices/shared/other/ui/web/index.ts","export const b = 2;");
  put(root,"src/slices/directions/sea/ship/ui/web/index.ts","export const c = 3;");
  for(const id of ["shared/tester","shared/other","directions/sea/ship"]) put(root,"src/slices/"+id+"/tests/check.test.ts","export const ok = true;");
  const here = "src/slices/shared/tester/ui/web/";
  put(root, here+"base.css",'@import "@platform/web/styles/base.css";');
  put(root, here+"index.ts",'import "react"; import "@platform/web/x.ts"; import "@slices/shared/other/ui/web/index.ts";');
  assert.equal(both(root), "");
  put(root, here+"index.ts",'import "@slices/directions/sea/ship/ui/web/index.ts";');
  assert.match(both(root), /forbidden dependency between scopes/);
  put(root, here+"index.ts",'import "@slices/shared/other/logic/private";');
  assert.match(both(root), /internals/);
  put(root, here+"index.ts",'import "@platform/web/../../../secrets";');
  assert.match(both(root), /forbidden|invalid/);
  put(root, here+"index.ts",'import "#leak";');
  put(root,"package.json",JSON.stringify({imports:{"#leak":"./src/slices/shared/other/logic/private.ts"}}));
  put(root,"tsconfig.json",JSON.stringify({compilerOptions:{paths:{"#leak":["./src/slices/shared/other/logic/private.ts"]}}}));
  assert.match(both(root), /invalid import alias/);
  put(root,here+"base.css",'@import "@slices/shared/other/ui/web/base.css";');
  assert.match(both(root), /invalid CSS path/);
});

test("an engine crate can use its math and a slice can climb only its declared module tree", () => {
  const root=made("rust-depth");
  put(root,"src/platform/core/src/lib.rs","use crate::math::Vec3;");
  put(root,"src/slices/shared/maps/feature.json",JSON.stringify({id:"shared/maps",title:"Maps",acceptance:["works"]}));
  put(root,"src/slices/shared/maps/logic/api.rs","pub mod adapters;");
  put(root,"src/slices/shared/maps/logic/adapters/mod.rs","pub mod transform;");
  const file="src/slices/shared/maps/logic/adapters/transform.rs";
  put(root,file,"use super::super::domain::Frame;");
  put(root,"src/slices/shared/maps/tests/basic.rs","#[test] fn works() {}");
  assert.equal(both(root),"");
  put(root,file,"use super::super::super::super::private::Frame;");
  assert.match(both(root), /leaves the slice module/);
  put(root,file,"use crate::math::Vec3;");
  assert.match(both(root), /reaches into the application/);
});
