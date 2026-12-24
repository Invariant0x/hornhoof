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
import { deriveRules, loadRules, rulesFor } from "./canon/rules.mjs";
import { buildRelease } from "./release.mjs";
import { auditSkillCanonAlignment } from "./skill-canon-audit.mjs";

// M03-1: one generator of projects, driven by standard/canon/rules.json. The control: on code before this step there is no
// standard/project.mjs and every test fails (output in the report).

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const generator = await import("./project.mjs").catch(() => ({}));
const createProject = (options) => generator.createProject({ ...world, ...options });
const addTarget = (options) => generator.addTarget({ ...world, ...options });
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
const canonCheck = (root, ...flags) => {
  const result = spawnSync(process.execPath, [join(world.systemDir, "bin/canon-check.mjs"), root, "--stage", "create", "--system", world.systemDir, ...flags], { encoding: "utf8", timeout: 120000 });
  return { code: result.status, out: `${result.stdout}${result.stderr}` };
};
const noEmpty = (root) => {
  const { files, dirs } = walk(root);
  for (const rel of files) assert.ok(statSync(join(root, rel)).size > 0, `empty file ${rel}`);
  for (const rel of dirs) assert.ok(readdirSync(join(root, rel)).length > 0, `empty folder ${rel}`);
};

const CASES = [
  { kind: "command", slug: "notes", targets: ["cli"], present: ["Cargo.toml", "src/app/cli/main.rs", "src/slices/shared/notes/logic/api.rs", "src/slices/shared/notes/contract/commands.json", "src/slices/shared/notes/tests/notes.rs"], absent: ["Cargo.lock", "target", "package.json", "src/platform"], none: /\/ui\/|view\.tsx/ },
  { kind: "web", slug: "notes", targets: ["web"], present: ["package.json", "tsconfig.json", "src/app/web/index.html", "src/app/web/main.tsx", "src/slices/shared/notes/ui/web/view.tsx", "src/slices/shared/notes/tests/notes.test.tsx"], absent: ["Cargo.toml", "src/app/server"], none: /server|api\/|fetch\(/ },
  { kind: "web", slug: "notes-server", targets: ["web", "server"], present: ["Cargo.toml", "src/app/server/src/main.rs", "src/app/web/main.tsx"], absent: [] },
  { kind: "multi", slug: "inventory", targets: ["web", "ios", "android"], present: [
    "src/app/web/main.tsx", "src/app/ios/App.swift", "src/app/android/MainActivity.kt", "src/platform/engine/contract/engine.json", "src/platform/engine/core/geometry.ts", "src/platform/engine/assets/objects.json",
    "src/platform/engine/targets/web/adapter.ts", "src/platform/engine/targets/ios/Adapter.swift", "src/platform/engine/targets/android/Adapter.kt", "src/platform/engine/tests/geometry.test.ts",
    "src/slices/shared/place-object/ui/web/view.tsx", "src/slices/shared/place-object/logic/place.ts", "src/slices/shared/place-object/ui/ios/PlaceView.swift", "src/slices/shared/place-object/ui/android/PlaceScreen.kt"], absent: ["src/app/server"] },
  { kind: "no-code", slug: "campaign", targets: [], present: ["README.md", "AGENTS.md", "project.json"], absent: ["src", "stack", "decisions", "runs"] },
];

for (const c of CASES) {
  test(`${c.kind} (${c.slug}, ${c.targets.join("+") || "no targets"}): created from the rules, canonical, no empty file or folder, passes canon-check create as a trial`, () => {
    const root = fresh(c.kind);
    const made = createProject({ kind: c.kind, slug: c.slug, title: `Проект ${c.slug}`, owner: "owner-1", targets: c.targets, root });
    const project = projectOf(root);
    assert.match(project.project_id, new RegExp(`^p-${c.slug}-[0-9a-f]{6}$`));
    assert.deepEqual(Object.keys(project).sort(), ["canon", "kind", "owner", "project_id", "targets", "title"]);
    assert.deepEqual({ kind: project.kind, targets: project.targets, canon: project.canon }, { kind: c.kind, targets: c.targets, canon: { version: world.version, release_id: world.releaseId } });
    assert.deepEqual(canonErrors({ root }), []);
    if (c.kind !== "no-code") assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
    noEmpty(root);
    const files = walk(root).files;
    for (const rel of c.present) assert.ok(files.includes(rel), `missing ${rel}`);
    for (const rel of c.absent) assert.ok(!existsSync(join(root, rel)), `extra ${rel}`);
    if (c.none) assert.ok(!files.filter((rel) => !rel.startsWith("standard/")).some((rel) => c.none.test(`/${rel}`)), "extra node");
    assert.ok(files.includes("standard/VERSION"));
    assert.match(made.report.join("\n"), /checked: tree and boundaries; not checked: /);
    const trial = canonCheck(root, "--trial");
    assert.equal(trial.code, 3, trial.out);
    assert.match(trial.out, /· trial ·/);
    const refused = canonCheck(root);
    assert.equal(refused.code, 1, refused.out);
    assert.match(refused.out, /no approval of release/);
  });
}

test("the report tells what was checked and what was not: tree and boundaries yes; native builds and devices no", () => {
  const multi = createProject({ kind: "multi", slug: "inventory", title: "Inventory", owner: "o", targets: ["web", "ios"], root: fresh("report") });
  assert.match(multi.report.join("\n"), /checked: tree and boundaries; not checked: native build, device/);
  const web = createProject({ kind: "web", slug: "notes", title: "Notes", owner: "o", targets: ["web"], root: fresh("report") });
  assert.match(web.report.join("\n"), /checked: tree and boundaries; not checked: .*client build/);
});

test("a command is a real Rust project: Cargo.toml without dependencies, main.rs mounts the slice through #[path]; no Cargo.lock, no target", () => {
  const root = fresh("command");
  createProject({ kind: "command", slug: "notes", title: "Notes", owner: "o", targets: ["cli"], root });
  const manifest = readFileSync(join(root, "Cargo.toml"), "utf8");
  assert.match(manifest, /^\[package\]/m);
  assert.doesNotMatch(manifest, /^\[dependencies\][^[]*=/m, "no third-party dependencies");
  assert.match(readFileSync(join(root, "src/app/cli/main.rs"), "utf8"), /#\[path = "[^"]*slices\/shared\/notes\/logic\/api\.rs"\]/);
  assert.ok(!existsSync(join(root, "Cargo.lock")) && !existsSync(join(root, "target")));
});

test("the same generation twice changes nothing: the tree of hashes is equal and the project_id stays", () => {
  const root = fresh("again");
  const args = { kind: "multi", slug: "inventory", title: "Inventory", owner: "o", targets: ["web", "ios"], root };
  createProject(args);
  const before = hashes(root);
  const again = createProject(args);
  assert.deepEqual(hashes(root), before);
  assert.deepEqual(again.created, []);
  assert.throws(() => createProject({ ...args, kind: "web", targets: ["web"] }), /already holds a project of another kind/);
});

test("add-target creates only the nodes of the new target; the rest stays byte for byte", () => {
  const root = fresh("target");
  createProject({ kind: "multi", slug: "inventory", title: "Inventory", owner: "o", targets: ["web"], root });
  const before = hashes(root);
  const added = addTarget({ root, target: "android" });
  const after = hashes(root);
  const changed = Object.keys(before).filter((rel) => before[rel] !== after[rel]);
  assert.deepEqual(changed.sort(), ["project.json"], "only project.json is rewritten among the old files");
  const fresh_ = Object.keys(after).filter((rel) => !(rel in before)).sort();
  assert.ok(fresh_.length >= 3 && fresh_.every((rel) => /android|Android|Kotlin|\.kt$/.test(rel) || rel.startsWith("src/platform/engine/targets/android")), `new files belong only to the target: ${fresh_.join(", ")}`);
  assert.deepEqual(added.created.sort(), fresh_);
  assert.deepEqual(projectOf(root).targets, ["web", "android"]);
  assert.deepEqual(canonErrors({ root }), []);
  noEmpty(root);
  assert.deepEqual(addTarget({ root, target: "android" }).created, [], "a target that is there adds nothing");
  assert.throws(() => addTarget({ root, target: "tvos" }), /target "tvos" is not part of kind multi/);
  assert.throws(() => addTarget({ root: fresh("none"), target: "ios" }), /no project\.json/);
});

test("bad requests are refused: unknown kind or target, a bad slug, a missing root, a release that is not in the system", () => {
  const ok = { kind: "web", slug: "notes", title: "Notes", owner: "o", targets: ["web"] };
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), kind: "game" }), /unknown kind "game"/);
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), targets: ["web", "ios"] }), /target "ios" is not part of kind web/);
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), slug: "Notes_1" }), /slug/);
  assert.throws(() => createProject({ ...ok, root: undefined }), /--root/);
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), releaseId: "1.0-000000000000" }), /the system has no such release/);
  assert.throws(() => createProject({ ...ok, root: fresh("bad"), targets: [] }), /at least one target is required/);
});

test("the kinds live in rules.json: a new generated node in the rules appears in the project, with no list in the generator", () => {
  const raw = structuredClone(loadRules());
  raw.kinds.command.generate.push({ path: "src/app/cli/ignored.txt", template: "common/gitignore", role: "How to run the command" });
  const root = fresh("rules");
  createProject({ kind: "command", slug: "notes", title: "Notes", owner: "o", targets: ["cli"], root, rules: raw });
  assert.ok(existsSync(join(root, "src/app/cli/ignored.txt")));
  const rules = deriveRules(loadRules(), "command");
  assert.deepEqual(rules.kind, "command");
});

test("a shared repository: projects/<project_id>/ for each project and one standard/ at the root equal to the release", () => {
  const repo = fresh("shared");
  const one = createProject({ kind: "web", slug: "notes", title: "Notes", owner: "o", targets: ["web"], root: repo, shared: true });
  const two = createProject({ kind: "command", slug: "tool", title: "Tool", owner: "o", targets: ["cli"], root: repo, shared: true });
  assert.notEqual(one.root, two.root);
  for (const made of [one, two]) {
    assert.equal(made.root, join(repo, "projects", projectOf(made.root).project_id));
    assert.ok(!existsSync(join(made.root, "standard")), "no copy of standard/ inside a project of a shared repository");
    assert.deepEqual(canonErrors({ root: made.root }), []);
    assert.equal(canonCheck(made.root, "--trial").code, 3, canonCheck(made.root, "--trial").out);
  }
  assert.ok(existsSync(join(repo, "standard/VERSION")), "one copy at the root");
  assert.equal(readdirSync(join(repo, "projects")).length, 2);
  // The copy at the root is compared with the release, for every project below.
  const version = join(repo, "standard/VERSION");
  chmodSync(version, 0o644);
  writeFileSync(version, "9.9\n");
  const result = canonCheck(one.root, "--trial");
  assert.equal(result.code, 1, result.out);
  assert.match(result.out, /standard\/VERSION: differs from the release/);
  // A shared repository whose standard/ is not the release refuses to take a new project.
  assert.throws(() => createProject({ kind: "web", slug: "other", title: "Other", owner: "o", targets: ["web"], root: repo, shared: true }), /standard\/ in the root of the shared repository differs from release/);
});

test("no-code: README and AGENTS say where decisions and runs go; the folders come with the first record", () => {
  const root = fresh("nocode");
  createProject({ kind: "no-code", slug: "campaign", title: "Campaign", owner: "o", targets: [], root });
  const agents = readFileSync(join(root, "AGENTS.md"), "utf8");
  assert.match(agents, /decisions\//);
  assert.match(agents, /runs\//);
  for (const part of [/decisions\/<id>\.md/, /runs\/<id>\/README\.md/, /appear with the first record/, /runs\/<id>\/artifacts\.json/, /node standard\/history\.mjs index \. --write/, /access\.json` limits what the tool hands out; real separation is a separate root with separate permissions/]) assert.match(agents, part);
  assert.ok(!existsSync(join(root, "decisions")) && !existsSync(join(root, "runs")) && !existsSync(join(root, "src")));
  mkdirSync(join(root, "decisions"));
  writeFileSync(join(root, "decisions/d-0001.md"), "---\nid: d-0001\nstatus: accepted\n---\n\nРешение.\n");
  assert.deepEqual(canonErrors({ root }), []);
});

const treeBytes = (root) => {
  const out = {};
  const walk = (dir) => { for (const e of readdirSync(dir, { withFileTypes: true })) { const p = join(dir, e.name); if (e.isDirectory()) { out[`${relative(root, p)}/`] = 1; walk(p); } else out[relative(root, p)] = readFileSync(p, "utf8"); } };
  if (existsSync(root)) walk(root);
  return out;
};

test("a refused creation leaves the root byte for byte as it was; so does a refused add-target", () => {
  const broken = JSON.parse(JSON.stringify(loadRules()));
  broken.kinds.web.generate.push({ path: "src/app/web/extra.md", template: "common/README.md", role: "breaks links" });
  for (const shared of [false, true]) {
    const root = fresh(shared ? "refuse-shared" : "refuse");
    mkdirSync(root); writeFileSync(join(root, "KEEP.txt"), "mine\n");
    const before = treeBytes(root);
    assert.throws(() => createProject({ kind: "web", slug: "notes", title: "N", owner: "o", targets: ["web"], root, shared, rules: broken }), /fails the canon/);
    assert.deepEqual(treeBytes(root), before, "after a refusal nothing is left");
  }
  const ok = fresh("refuse-add");
  createProject({ kind: "multi", slug: "field", title: "F", owner: "o", targets: ["web"], root: ok });
  const before = treeBytes(ok);
  const rules = JSON.parse(JSON.stringify(loadRules()));
  rules.kinds.multi.generate.push({ path: "src/app/ios/Extra.md", template: "common/README.md", role: "breaks links", target: "ios" });
  assert.throws(() => addTarget({ root: ok, target: "ios", rules }), /fails the canon/);
  assert.deepEqual(treeBytes(ok), before);
});

// The core of an engine is bound by the engine's contract, not by words: it exports exactly what contract/engine.json lists.
const engine = (name) => { const root = fresh(name); createProject({ kind: "multi", slug: "field", title: "F", owner: "o", targets: ["web"], root }); return root; };
const append = (root, rel, text) => writeFileSync(join(root, rel), `${readFileSync(join(root, rel), "utf8")}${text}`);
const GEOMETRY = "src/platform/engine/core/geometry.ts";
const CONTRACT = "src/platform/engine/contract/engine.json";

test("engine core: a fresh multi passes, and place-object/logic uses inside from the core", () => {
  const root = engine("core-ok");
  assert.match(readFileSync(join(root, "src/slices/shared/place-object/logic/place.ts"), "utf8"), /import \{ inside \} from "#engine"/);
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
  const contract = JSON.parse(readFileSync(join(root, CONTRACT), "utf8"));
  assert.deepEqual(contract.exports.map((e) => e.name).sort(), ["Point", "inside"]);
});

test("engine core: an export the contract does not declare is an error, however it is written", () => {
  for (const code of ["export const taken = (n: number): number => n;", "export function taken(n: number): number { return n; }", "const taken = 1;\nexport { taken };", "export type Taken = number;"]) {
    const root = engine("core-extra");
    append(root, GEOMETRY, `\n${code}\n`);
    assert.throws(() => validateBoundaries(["all"], { root }), /core export not declared in the engine contract: taken|core export not declared in the engine contract: Taken/, code);
  }
});

test("engine core: a declared export that is missing, or whose signature differs, is an error", () => {
  const root = engine("core-sig");
  const contract = JSON.parse(readFileSync(join(root, CONTRACT), "utf8"));
  contract.exports.find((e) => e.name === "inside").signature = "(bounds: number) => boolean";
  writeFileSync(join(root, CONTRACT), JSON.stringify(contract));
  assert.throws(() => validateBoundaries(["all"], { root }), /core export signature differs from the engine contract: inside/);
  contract.exports.push({ name: "ghost", kind: "function", signature: "() => void" });
  writeFileSync(join(root, CONTRACT), JSON.stringify(contract));
  assert.throws(() => validateBoundaries(["all"], { root }), /the engine contract declares an export the core lacks: ghost/);
});

test("engine core: a type of a slice in the engine contract is an error", () => {
  const root = engine("core-contract");
  const contract = JSON.parse(readFileSync(join(root, CONTRACT), "utf8"));
  contract.exports.find((e) => e.name === "inside").signature = '(bounds: number, point: import("@contract").Point) => boolean';
  writeFileSync(join(root, CONTRACT), JSON.stringify(contract));
  assert.throws(() => validateBoundaries(["all"], { root }), /the engine contract references a slice/);
});

test("engine core: an import of a slice or of the app from the core is an error", () => {
  for (const spec of ["../../../slices/shared/place-object/logic/place", "../../../app/web/main"]) {
    const root = engine("core-import");
    writeFileSync(join(root, GEOMETRY), `import "${spec}";\n${readFileSync(join(root, GEOMETRY), "utf8")}`);
    assert.throws(() => validateBoundaries(["all"], { root }), /the engine core imports a slice or the application/, spec);
  }
});

test("engine core: the generation report names the boundary honestly", () => {
  const made = createProject({ kind: "multi", slug: "field", title: "F", owner: "o", targets: ["web"], root: fresh("core-report") });
  assert.ok(made.report.some((line) => /general math and not a slice rule.*engine contract and review/.test(line)), made.report.join("\n"));
});

// The checks of boundaries read TypeScript. A release names the version of `typescript` it was made with (release.json: toolchain) and the
// launcher refuses a release whose toolchain has no such package: a project of kind multi is never checked with the engine rule skipped.
test("typescript missing or of another version in the toolchain of the release: the launcher refuses, never a silent pass", () => {
  const systemDir = join(base, "system-no-ts");
  const bare = buildRelease({ sourceRoot: REPO, systemDir, toolchain: join(base, "nowhere") });
  const root = fresh("no-ts");
  createProject({ kind: "multi", slug: "field", title: "F", owner: "o", targets: ["web"], root });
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

// M03.md item 32: unused branches are not created. The canon knows the targets of a project (project.json: targets) and refuses the branch of a
// target that is not declared: src/app/<target>, src/slices/*/ui/<target>, src/platform/engine/targets/<target>.
const withTargets = (name, targets) => { const root = fresh(name); createProject({ kind: "multi", slug: "field", title: "F", owner: "o", targets, root }); return root; };
const put = (root, rel, text = "// x\n") => { mkdirSync(dirname(join(root, rel)), { recursive: true }); writeFileSync(join(root, rel), text); };
const both = (root) => {
  const errors = [...canonErrors({ root })];
  try { validateBoundaries(["all"], { root }); } catch (error) { errors.push(...String(error.message).split("\n")); }
  return errors.join("\n");
};

test("targets: a branch of an undeclared target is an error in the app, in the ui of a slice and in the engine adapters", () => {
  for (const rel of ["src/app/ios/App.swift", "src/slices/shared/place-object/ui/ios/PlaceView.swift", "src/platform/engine/targets/ios/Adapter.swift"]) {
    const root = withTargets("branch", ["web", "android"]);
    assert.equal(both(root), "", "a fresh multi with web and android passes");
    put(root, rel, "// ios\n");
    assert.match(both(root), /branch of target ios without that target in project\.json/, rel);
  }
});

test("targets: ui/shared is allowed with two or more targets and not with one", () => {
  const two = withTargets("shared2", ["web", "android"]);
  put(two, "src/slices/shared/place-object/ui/shared/Common.kt", "// shared\n");
  assert.equal(both(two), "");
  const one = withTargets("shared1", ["web"]);
  put(one, "src/slices/shared/place-object/ui/shared/Common.kt", "// shared\n");
  assert.match(both(one), /branch shared is allowed with 2 or more targets/);
});

test("targets: add-target after the rule passes and opens the branch", () => {
  const root = withTargets("add", ["web"]);
  addTarget({ root, target: "ios" });
  assert.equal(both(root), "");
  assert.ok(existsSync(join(root, "src/app/ios/App.swift")));
});

test("targets: a project of a kind with targets must declare them, and only the kind's own", () => {
  const root = withTargets("declare", ["web"]);
  const file = join(root, "project.json");
  const project = JSON.parse(readFileSync(file, "utf8"));
  delete project.targets;
  writeFileSync(file, JSON.stringify(project));
  assert.throws(() => rulesFor(root), /no targets/);
  project.targets = ["web", "tvos"];
  writeFileSync(file, JSON.stringify(project));
  assert.throws(() => rulesFor(root), /target "tvos" is not part of kind multi/);
});

// The slices must not form a cycle: A imports the public entry of B and B the public entry of A (or a longer ring). Imports of contract/ only
// are data and types, not a dependency of behaviour, and are not edges (M03-3 finding; rules.json: dependencies.<set>.sliceCycles).
function webWith(names) {
  const root = fresh("cycle");
  createProject({ kind: "web", slug: "notes", title: "N", owner: "o", targets: ["web"], root });
  for (const name of names) {
    const dir = join(root, "src/slices/shared", name);
    for (const rel of ["contract/note.ts", "logic/notes.ts", "ui/web/view.tsx", "tests/notes.test.tsx"]) put(root, `src/slices/shared/${name}/${rel}`, readFileSync(join(root, "src/slices/shared/notes", rel), "utf8"));
    put(root, `src/slices/shared/${name}/feature.json`, JSON.stringify({ id: `shared/${name}`, title: name, acceptance: ["Проверка."] }));
    put(root, `src/slices/shared/${name}/ui/web/index.tsx`, 'export { default } from "./view";\n');
    assert.ok(existsSync(dir));
  }
  return root;
}
const importIn = (root, from, to, kind) => {
  const file = join(root, `src/slices/shared/${from}/ui/web/view.tsx`);
  const spec = kind === "entry" ? `../../../${to}/ui/web/index` : `../../../${to}/contract/note`;
  writeFileSync(file, `${kind === "entry" ? `import ${to}View from "${spec}";\nvoid ${to}View;\n` : `import type { Note as ${to}Note } from "${spec}";\nexport type { ${to}Note };\n`}${readFileSync(file, "utf8")}`);
};

test("slice cycles: two slices importing each other's public entry, and a ring of three, are errors; a chain is not", () => {
  const two = webWith(["a", "b"]);
  importIn(two, "a", "b", "entry"); importIn(two, "b", "a", "entry");
  assert.match(both(two), /slice cycle \(public entries and operation calls\): .*a.*b.*a/);
  const three = webWith(["a", "b", "c"]);
  importIn(three, "a", "b", "entry"); importIn(three, "b", "c", "entry"); importIn(three, "c", "a", "entry");
  assert.match(both(three), /slice cycle \(public entries and operation calls\): (shared\/a → shared\/b → shared\/c → shared\/a)/);
  const chain = webWith(["a", "b", "c"]);
  importIn(chain, "a", "b", "entry"); importIn(chain, "b", "c", "entry");
  assert.equal(both(chain), "");
});

test("slice cycles: imports of contract/ only are data, not a cycle", () => {
  const root = webWith(["a", "b"]);
  importIn(root, "a", "b", "contract"); importIn(root, "b", "a", "contract");
  assert.equal(both(root), "");
});

test("slice cycles: the slices of Hornhoof itself form no cycle", () => {
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: REPO }));
});

test("new-project isolation: fresh projects start with empty frozen.json, pass canon-check and canon-skill, and block foreign writes and imports", () => {
  const createdWeb = createProject({ root: fresh("iso-web"), kind: "web", targets: ["web"], slug: "iso-web", title: "Iso Web", owner: "captain" });
  const createdCmd = createProject({ root: fresh("iso-cmd"), kind: "command", targets: ["cli"], slug: "iso-cmd", title: "Iso Cmd", owner: "captain" });
  const sharedDir = fresh("iso-shared");
  const sharedA = createProject({ root: sharedDir, shared: true, kind: "web", targets: ["web"], slug: "shared-a", title: "Shared A", owner: "captain" });

  for (const root of [createdWeb.root, createdCmd.root]) {
    const frozen = JSON.parse(readFileSync(join(root, "standard/frozen.json"), "utf8"));
    assert.deepEqual(frozen.entries, [], `${root}: fresh project must have empty frozen.json`);
    const checked = canonCheck(root, "--trial");
    assert.equal(checked.code, 3, checked.out);
    assert.equal(auditSkillCanonAlignment(root).ok, true);
  }
  const sharedFrozen = JSON.parse(readFileSync(join(sharedDir, "standard/frozen.json"), "utf8"));
  assert.deepEqual(sharedFrozen.entries, [], "shared repo must have empty frozen.json");
  assert.equal(canonCheck(sharedA.root, "--trial").code, 3);

  // Adding a second slice that attempts a foreign Store::write_json, foreign for_slice, or direct cross-slice import must fail canon-check.
  const sliceB = join(createdWeb.root, "src/slices/shared/other");
  mkdirSync(join(sliceB, "logic"), { recursive: true });
  mkdirSync(join(sliceB, "ui/web"), { recursive: true });
  mkdirSync(join(sliceB, "tests"), { recursive: true });
  writeFileSync(join(sliceB, "feature.json"), JSON.stringify({ id: "shared/other", title: "Other", acceptance: ["ok"] }));
  writeFileSync(join(sliceB, "ui/web/view.tsx"), 'import Internal from "../../../notes/ui/web/note";\nexport default function V() { return Internal; }\n');
  writeFileSync(join(sliceB, "tests/view.test.tsx"), "export const ok = true;\n");
  writeFileSync(join(sliceB, "logic/api.rs"), [
    'pub(super) fn bad(s: &app_platform::storage::Store) {',
    '  let _ = s.for_slice("shared/notes");',
    '  let _ = app_platform::storage::Store::write_json(s, "state/notes.json", &1);',
    "}",
    "",
  ].join("\n"));

  const rejected = canonCheck(createdWeb.root, "--trial");
  assert.equal(rejected.code, 1, `expected failure on foreign write + cross-slice import, got:\n${rejected.out}`);
  assert.match(rejected.out, /write to another's key shared\/notes/);
  assert.match(rejected.out, /unbound call Store::write_json/);
  assert.match(rejected.out, /import of another slice's internals shared\/notes/);
});

test("a private tree cannot claim the release while changing its standard or keeping a different pin", () => {
  const root = fresh("pin");
  const spec = { kind: "multi", targets: ["web"], root, title: "P", slug: "pin", owner: "captain" };
  createProject(spec);
  const entry = join(root, "standard/tree.mjs");
  const original = readFileSync(entry, "utf8");
  writeFileSync(entry, original + "\n");
  const before = hashes(root);
  assert.throws(() => createProject(spec), /standard.*release/);
  assert.throws(() => addTarget({ root, target: "android" }), /standard.*release/);
  assert.deepEqual(hashes(root), before);
  writeFileSync(entry, original);
  const project = projectOf(root);
  project.canon.release_id = "1.0-000000000000";
  writeFileSync(join(root, "project.json"), JSON.stringify(project));
  assert.throws(() => createProject(spec), /pin|release/i);
  assert.throws(() => addTarget({ root, target: "ios" }), /pin|release/i);
});

test("the generator refuses a changed release before writing even the first file", () => {
  const systemDir = fresh("bad-release");
  const release = buildRelease({ sourceRoot: REPO, systemDir });
  const file = join(release.dir, "standard/tree.mjs");
  chmodSync(file, 0o644);
  writeFileSync(file, "export const fake = true;\n");
  const root = fresh("no-creation");
  assert.throws(() => createProject({ kind: "web", slug: "plain", title: "Name", owner: "a",
    targets: ["web"], root, systemDir, releaseId: release.release_id }), /release.*chang|hash/);
  assert.equal(existsSync(root), false);
});
