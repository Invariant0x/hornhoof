import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { loadRules, deriveRules } from "./canon/rules.mjs";
import { canonErrors } from "./canon.mjs";
import { directory } from "./slices.mjs";
import { ownershipErrors } from "./ownership.mjs";
import { treeErrors } from "./tree.mjs";

// The memo module is loaded on its own: before the step it does not exist and only the memo tests may fail for it.
const memo = await import("./memo.mjs").catch(() => ({}));
const renderMemo = (...args) => memo.renderMemo(...args);
const memoErrors = (...args) => memo.memoErrors(...args);

// M03-0: the rules live in standard/canon/rules.json and nowhere else. These tests are the control of the step:
// they fail on code that still keeps a list of its own (the control output is in the report) and pass once every
// check, the generator and the memo read the file.

const HERE = dirname(fileURLToPath(import.meta.url));
const FEATURE = (id) => JSON.stringify({ id, title: id, acceptance: ["Works"] }, null, 2) + "\n";
const PROJECT = JSON.stringify({ project_id: "p-demo-1a2b3c", title: "Demo", owner: "captain", kind: "web-server", targets: ["web", "server"] });

function write(root, files) {
  for (const [rel, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, rel)), { recursive: true });
    writeFileSync(join(root, rel), content);
  }
}

/** A small canonical project of the web-server kind with its memo generated from the shipped rules. */
function project(t, extra = {}, { memo: withMemo = true } = {}) {
  const root = mkdtempSync(join(tmpdir(), "canon-source-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  write(root, {
    "project.json": PROJECT,
    "package.json": JSON.stringify({ name: "demo", type: "module", dependencies: { react: "^19.0.0" }, devDependencies: { vitest: "^4.0.0" } }),
    "tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@contract": ["./src/platform/web/contract.ts"] } } }),
    "Cargo.toml": "[workspace]\nmembers = []\n",
    ".gitignore": "/target/\n",
    "README.md": "# demo\n",
    "AGENTS.md": "# agents\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "ARCHITECTURE.md": "# architecture\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "standard/README.md": "# standard\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "src/platform/web/contract.ts": "export type Feature = { id: string; title: string; endpoint: string };\n",
    "standard/frozen.json": JSON.stringify({ entries: [] }),
    "src/slices/shared/a/feature.json": FEATURE("shared/a"),
    "src/slices/shared/a/logic/api.rs": 'pub(super) fn router() {}\nconst KEY: &str = "shared/a";\n',
    "src/slices/shared/a/ui/web/view.tsx": 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
    "src/slices/shared/a/tests/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    ...extra,
  });
  if (withMemo) memo.writeMemo?.({ root });
  return root;
}

const withRules = (change) => {
  const raw = structuredClone(loadRules());
  change(raw);
  return raw;
};
const failing = (errors, pattern) => assert.ok(errors.some((e) => pattern.test(e)), `expected ${pattern}, got:\n${errors.join("\n")}`);

// --- 1. no list of the canon is kept in code ---

const KNOWN_NAMES = /\b(?:const|let|var)\s+(?:SRC_DIRS|ROOT_FILES(?:_MD)?|ROOT_DIRS|PRODUCTS|PUBLIC_IMPORTS|PLATFORM_MODULES_FOR_SLICES|SLICE_ROOT_RUST_FILES|SLICE_NODES|UI_TARGETS|BANNED_NAMES|BANNED_IN_SLICE|APP_RULE_FILES|PLATFORM_SERVER_FILES|DECISION_FILES|OLD_ROOTS|MOVED_ROOTS|WRITERS|CONTRACT_ALIAS|CORE_DIR|SLICE_ID)\b/;
const GENERIC = new Set(["core", "server", "web", "app", "platform", "slices", "src", "standard", "stack", "decisions", "Cargo.toml", "Cargo.lock", "package.json", "tsconfig.json", "node_modules", "target", "dist", ".git", "README.md"]);

/** What a source file keeps of the canon on its own: a declaration of a known list, or a quoted value that only the rules file should hold. */
export function hardcodedLists(source, rules) {
  const distinctive = new Set([
    ...Object.values(rules.srcTree).flat(), ...rules.deps.publicImports, ...rules.deps.platformModules, ...rules.ownership.writers,
    ...rules.ownership.dataBinders, ...rules.ownership.privateBinders, ...rules.ownership.pathWriters,
    ...rules.slice.logicRootFiles, ...rules.bannedNames, ...rules.slice.bannedNames, ...rules.root.files,
  ]);
  const found = [];
  const declared = source.match(KNOWN_NAMES);
  if (declared) found.push(`объявление ${declared[0]}`);
  for (const value of distinctive) if (!GENERIC.has(value) && source.includes(`"${value}"`)) found.push(`строка «${value}»`);
  return found;
}

test("no check keeps a list of the canon: tree, boundaries, ownership, slices and the generator read rules.json", () => {
  const rules = deriveRules(loadRules(), "web-server");
  const sources = readdirSync(HERE).filter((name) => name.endsWith(".mjs") && !name.endsWith(".test.mjs") && name !== "fixture-paths.mjs");
  const bad = sources.flatMap((name) => hardcodedLists(readFileSync(join(HERE, name), "utf8"), rules).map((what) => `${name}: ${what}`));
  assert.deepEqual(bad, [], "списки канона должны жить только в standard/canon/rules.json");
});

test("the detector sees a returning list and lets a reader of the rules pass", () => {
  const rules = deriveRules(loadRules(), "web-server");
  assert.ok(hardcodedLists('const ROOT_FILES = new Set(["Cargo.toml"]);\n', rules).length, "an old declaration");
  assert.ok(hardcodedLists('const allowed = ["#controls", "#api"];\n', rules).length, "a literal list of public imports");
  assert.ok(hardcodedLists('const writers = new Set(["resource", "commit_as"]);\n', rules).length, "the writers");
  assert.deepEqual(hardcodedLists("const ROOT = rules.root.files; const src = rules.srcTree;\n", rules), []);
});

// --- 2. a change in rules.json changes what the checks do ---

test("editing rules.json changes the tree check, the boundary check, the ownership check and the slice folder", (t) => {
  const root = project(t, { "src/app/launcher/main.rs": "fn main() {}\n" });
  assert.deepEqual(treeErrors({ root }), []);
  const without = withRules((r) => { r.nodes["web-server"].tree.app = ["server", "web"]; });
  failing(treeErrors({ root, rules: without }), /src\/app\/launcher: не входит в дерево/);

  const bad = project(t, { "src/slices/shared/a/ui/web/Use.tsx": 'import { read } from "#storage";\nexport default read;\n' });
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: bad }));
  const noStorage = withRules((r) => { r.dependencies["web-server"].publicImports = ["#controls", "#locale", "#api"]; });
  assert.throws(() => validateBoundaries(["all"], { root: bad, rules: noStorage }), /#storage/);

  const write = project(t, { "src/slices/shared/a/logic/api.rs": 'fn w() { app_platform::documents::put_as("shared/b", 1); }\n' });
  assert.deepEqual(ownershipErrors({ root: write }), []);
  const putAs = withRules((r) => { r.ownership["web-server"].writers = ["resource", "commit_as", "put_as"]; });
  failing(ownershipErrors({ root: write, rules: putAs }), /запись в чужой ключ shared\/b/);

  const moved = withRules((r) => { r.slices.root = "src/features"; });
  assert.equal(directory("shared/a", root), "src/slices/shared/a");
  assert.equal(directory("shared/a", root, moved), "src/features/shared/a");
});

test("the memo is generated from the rules: a change of a role changes it", () => {
  const rules = deriveRules(loadRules(), "web-server");
  const changed = deriveRules(withRules((r) => { r.nodes["web-server"].places["src/app"].role = "Новая роль узла"; }), "web-server");
  assert.match(renderMemo("AGENTS.md", changed), /Новая роль узла/);
  assert.doesNotMatch(renderMemo("AGENTS.md", rules), /Новая роль узла/);
});

// --- 3. the memo between the marks is compared byte by byte ---

test("the memo of AGENTS.md, ARCHITECTURE.md and standard/README.md must equal what the rules generate", (t) => {
  const root = project(t);
  assert.deepEqual(memoErrors({ root }), []);
  assert.deepEqual(canonErrors({ root }), []);
  for (const file of ["AGENTS.md", "ARCHITECTURE.md", "standard/README.md"]) {
    const full = join(root, file);
    const text = readFileSync(full, "utf8");
    writeFileSync(full, text.replace("<!-- canon:end -->", "Лишняя строка.\n<!-- canon:end -->"));
    failing(memoErrors({ root }), new RegExp(`${file.replace(".", "\\.")}: памятка расходится с standard/canon/rules.json`));
    failing(canonErrors({ root }), /памятка расходится/);
    writeFileSync(full, text.replaceAll("<!-- canon:begin -->", "").replaceAll("<!-- canon:end -->", ""));
    failing(memoErrors({ root }), new RegExp(`${file.replace(".", "\\.")}: нет меток`));
    writeFileSync(full, text);
  }
  assert.deepEqual(memoErrors({ root }), []);
  // The text outside the marks is the author's own.
  const agents = join(root, "AGENTS.md");
  writeFileSync(agents, readFileSync(agents, "utf8") + "\nПосле меток — своё.\n");
  assert.deepEqual(memoErrors({ root }), []);
});

test("the memo of AGENTS.md gives the owner's table of places: every role is filled", () => {
  const memo = renderMemo("AGENTS.md", deriveRules(loadRules(), "web-server"));
  for (const row of [
    ["decisions/", "Решения, утверждённые эскизы, план и история изменений"],
    ["standard/", "Версия канона, шаблоны, проверки и их тесты"],
    ["stack/<target>/ либо предписанное самим стеком место", "Настройка сборки конкретной цели, упаковка, инструменты"],
    ["src/app/<target>/", "Запуск, маршрутизация и сборка зависимостей"],
    ["src/platform/", "Повторно используемые технические механизмы"],
    ["src/external/<slice>/", "Импортированный внешний контракт, только чтение"],
    ["src/slices/<id>/feature.json", "Функция и локальные критерии"],
    ["src/slices/<id>/contract/", "Публичные команды, события, форматы"],
    ["src/slices/<id>/logic/", "Правила, проверки прав и изменение собственных данных"],
    ["src/slices/<id>/ui/<target>/", "Экраны и клиентские ресурсы"],
    ["src/slices/<id>/tests/", "Проверки поведения, отказов и контрактов"],
  ]) assert.ok(memo.includes(`| ${row[1]} | ${row[0]} |`), `нет строки «${row[1]}» → ${row[0]}`);
  assert.doesNotMatch(memo, /…/);
});

// --- 4. the kind of a project is named, never assumed ---

test("a project needs project.json with a known kind; the tree check says so", (t) => {
  const none = project(t, {}, { memo: false });
  rmSync(join(none, "project.json"));
  failing(treeErrors({ root: none }), /project\.json: нет файла; без него канон не знает вид проекта/);
  const unknown = project(t, { "project.json": JSON.stringify({ project_id: "p-demo-1a2b3c", title: "Demo", owner: "captain", kind: "other" }) }, { memo: false });
  failing(treeErrors({ root: unknown }), /неизвестный kind «other»/);
  const bad = project(t, { "project.json": JSON.stringify({ project_id: "demo", title: "Demo", owner: "captain", kind: "web-server", targets: ["web", "server"] }) }, { memo: false });
  failing(treeErrors({ root: bad }), /project_id вида p-<имя>-<6 hex>/);
  assert.deepEqual(treeErrors({ root: project(t) }), []);
});

// --- 5. secrets and installation data are not sources ---

test("secrets, keys, databases and installation data inside the tree fail; a template without values passes", (t) => {
  for (const [file, content] of [
    ["src/slices/shared/a/logic/.env", "TOKEN=abc\n"],
    ["src/platform/web/.env.local", "X=1\n"],
    ["stack/docker/server.pem", "-----BEGIN CERTIFICATE-----\n"],
    ["stack/docker/tls.key", "key\n"],
    ["stack/keys/id_rsa", "key\n"],
    ["stack/keys/id_rsa.pub", "ssh-rsa AAAA\n"],
    ["src/slices/shared/a/tests/store.sqlite", "SQLite"],
    ["src/slices/shared/a/tests/data.db", "db"],
    ["decisions/state/project.json", "{\"revision\":1}\n"],
  ]) failing(treeErrors({ root: project(t, { [file]: content }, { memo: false }) }), new RegExp(`${file.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}: секрет или данные установки`));
  // A template that only names the variables is documentation.
  for (const body of ["# Токен выдаёт владелец\nAPP_TOKEN=\nAPP_URL=<адрес сервера>\n", "APP_TOKEN=\n"]) {
    assert.deepEqual(treeErrors({ root: project(t, { "stack/docker/.env.example": body }, { memo: false }) }), []);
  }
  failing(treeErrors({ root: project(t, { "stack/docker/.env.example": "APP_TOKEN=abc123\n" }, { memo: false }) }), /stack\/docker\/\.env\.example:1: шаблон переменных не должен содержать значений/);
  // Build products are outside the tree and are not looked into.
  assert.deepEqual(treeErrors({ root: project(t, { "target/debug/secret.key": "k\n", "node_modules/p/.env": "X=1\n" }, { memo: false }) }), []);
});

// --- a module of the platform that only one slice may import ---

const sliceFiles = (name, id, api) => ({
  [`src/slices/${id}/feature.json`]: FEATURE(id),
  [`src/slices/${id}/logic/api.rs`]: api,
  [`src/slices/${id}/ui/web/view.tsx`]: 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
  [`src/slices/${id}/tests/view.test.tsx`]: 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
});

test("a restricted platform module (app_platform::system) is open to the slice the rules name and to no other, by any path", (t) => {
  const own = project(t, sliceFiles("canon-approval", "shared/canon-approval", "use app_platform::system::Store;\npub(super) fn router() { app_platform::system::open(); }\n"));
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: own }));
  for (const [what, api] of [
    ["a use", "use app_platform::system::Store;\npub(super) fn router() {}\n"],
    ["a path in a body", "pub(super) fn router() { app_platform::system::open(); }\n"],
    ["a group", "use app_platform::{documents, system};\npub(super) fn router() {}\n"],
    ["an alias of the module", "use app_platform::system as sys;\npub(super) fn router() {}\n"],
    ["a glob", "use app_platform::system::*;\npub(super) fn router() {}\n"],
    ["a raw identifier", "use app_platform::r#system::Store;\npub(super) fn router() {}\n"],
  ]) {
    const root = project(t, sliceFiles("other", "shared/other", api));
    assert.throws(() => validateBoundaries(["all"], { root }), /недопустимое: app_platform::system/, what);
  }
  // The permission lives in rules.json: without the slice in the list the owner of the module loses it too.
  const closed = withRules((r) => { r.dependencies["web-server"].platformModulesRestricted = { system: [] }; });
  assert.throws(() => validateBoundaries(["all"], { root: own, rules: closed }), /app_platform::system/);
  // A module that is neither common nor restricted stays forbidden for everyone.
  const nothing = withRules((r) => { delete r.dependencies["web-server"].platformModulesRestricted.system; });
  assert.throws(() => validateBoundaries(["all"], { root: own, rules: nothing }), /app_platform::system/);
});

test("generated guidance and checks use the same module roles and review thresholds", () => {
  const r = loadRules();
  const next = structuredClone(r);
  next.quality.thresholds.functionLines++;
  next.dependencies["web-server"].platformInternal.push("private_engine");
  const result = deriveRules(next, "web-server");
  assert.ok(result.platformServiceFiles.test("src/app/server/src/private_engine.rs"));
  assert.ok(!result.deps.platformModules.has("private_engine"));
  const memo = renderMemo("ARCHITECTURE.md", result);
  assert.ok(memo.includes("private_engine"));
  assert.ok(memo.includes("это " + next.quality.thresholds.functionLines + " строк"));
  assert.notEqual(memo, renderMemo("ARCHITECTURE.md", deriveRules(r, "web-server")));
});
