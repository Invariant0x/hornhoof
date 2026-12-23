import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { deriveRules, loadRules } from "./canon/rules.mjs";
import { writeMemo } from "./memo.mjs";

// The slice root Rust files are data of the canon (rules.json), no longer a constant of the check.
const SLICE_ROOT_RUST_FILES = deriveRules(loadRules(), "web-server").slice.logicRootFiles;
import { canonErrors, validateCanon, validateClean, validateMerged } from "./canon.mjs";
import { contractErrors, updateLock } from "./contracts.mjs";
import { isFrozenRead } from "./frozen.mjs";
import { treeErrors } from "./tree.mjs";

// The negative samples of the canon (MAP §5). Every one is built in a temporary copy and must fail; the positive one must pass.

const generator = fileURLToPath(new URL("./feature.mjs", import.meta.url));

function write(root, files) {
  for (const [rel, content] of Object.entries(files)) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

const FEATURE = (id) => JSON.stringify({ id, title: id, acceptance: ["Works"] }, null, 2) + "\n";
const VIEW = 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n';
const SPEC = 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n';

/** A canonical repository with two slices: `a` (with a contract and a public entry) and `b`. */
function slice(name, id, extra = {}) {
  const base = `src/slices/${id}`;
  return {
    [`${base}/feature.json`]: FEATURE(id),
    [`${base}/logic/api.rs`]: `pub(super) fn router() {}\nconst KEY: &str = "${id}";\n`,
    [`${base}/ui/web/view.tsx`]: VIEW,
    [`${base}/tests/view.test.tsx`]: SPEC,
    ...Object.fromEntries(Object.entries(extra).map(([path, content]) => [`${base}/${path}`, content])),
  };
}

function fixture(t, extra = {}) {
  const root = mkdtempSync(join(tmpdir(), "canon-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  write(root, {
    "project.json": JSON.stringify({ project_id: "p-fixture-1a2b3c", title: "Fixture", owner: "captain", kind: "web-server", targets: ["web", "server"] }),
    "package.json": JSON.stringify({ name: "fixture", type: "module", dependencies: { react: "^19.0.0" }, devDependencies: { vitest: "^4.0.0" } }),
    "tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@contract": ["./src/platform/web/contract.ts"] } } }),
    "Cargo.toml": '[workspace]\nmembers = []\n',
    ".gitignore": "/target/\n",
    "README.md": "# fixture\n",
    "AGENTS.md": "# agents\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "ARCHITECTURE.md": "# architecture\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "standard/README.md": "# standard\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "src/platform/web/contract.ts": "export type Feature = { id: string; title: string; endpoint: string };\n",
    "standard/frozen.json": JSON.stringify({ entries: [] }),
    ...slice("a", "shared/a", {
      "ui/web/index.ts": 'export { default } from "./view";\n',
      "contract/shape.ts": "export interface Reading { id: string; value: number; note?: string }\n",
    }),
    ...slice("b", "shared/b"),
    ...extra,
  });
  writeMemo({ root }); // the memo between the marks is generated, as in a real project
  return root;
}

const failing = (errors, pattern, what = "") => assert.ok(errors.some((e) => pattern.test(e)), `${what ? `${what}: ` : ""}expected ${pattern}, got:\n${errors.join("\n")}`);

test("positive sample: a canonical tree passes the tree, ownership, contract and boundary checks", (t) => {
  const root = fixture(t, { "src/slices/shared/b/ui/web/Uses.tsx": 'import A from "../../../a/ui/web/index";\nexport default A;\n' });
  assert.deepEqual(canonErrors({ root }), []);
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
});

test("sample 1: a wrong path fails the tree check (rule in the server, helpers, an empty folder, a stub)", (t) => {
  for (const [name, files, pattern] of [
    ["rule document in src/app/server", { "src/app/server/src/document.rs": "pub fn rule() -> u8 { 1 }\n" }, /правило данных принадлежит срезу/],
    ["helpers folder", { "src/slices/shared/a/logic/helpers/x.rs": "pub fn x() -> u8 { 1 }\n" }, /каталог-свалка/],
    ["misc folder outside slices", { "src/platform/web/misc/x.ts": "export const x = 1;\n" }, /каталог-свалка/],
    ["utils folder in a slice", { "src/slices/shared/a/ui/web/utils/x.ts": "export const x = 1;\n" }, /каталог-свалка в срезе/],
    ["stub file", { "src/slices/shared/a/ui/web/todo.ts": "// TODO\n" }, /пустая заглушка/],
    ["gitkeep", { "src/slices/shared/a/logic/.gitkeep": "" }, /пустая заглушка/],
    ["extra node in a slice", { "src/slices/shared/a/notes.md": "text\n" }, /лишний узел/],
    ["slice without tests", { "src/slices/shared/c/feature.json": FEATURE("shared/c"), "src/slices/shared/c/logic/api.rs": "fn r() {}\n", "src/slices/shared/c/ui/web/view.tsx": VIEW }, /нет обязательного узла/],
    ["id not first", { "src/slices/shared/b/feature.json": JSON.stringify({ title: "B", id: "shared/b", acceptance: ["x"] }) }, /id должно быть первым/],
    ["folder disagrees with its complete id", { "src/slices/shared/d/feature.json": FEATURE("shared/e"), "src/slices/shared/d/logic/api.rs": "fn r() {}\n", "src/slices/shared/d/ui/web/view.tsx": VIEW, "src/slices/shared/d/tests/view.test.tsx": SPEC }, /не совпадает с id/],
    ["unlisted root file", { "notes.txt": "x\n" }, /не входит в перечень корня/],
    ["unlisted folder in src", { "src/misc2/x.ts": "export const x = 1;\n" }, /не входит в дерево/],
  ]) {
    const root = fixture(t, files);
    failing(treeErrors({ root }), pattern);
    assert.ok(name);
  }
  const empty = fixture(t);
  mkdirSync(join(empty, "src/slices/shared/a/ui/web/empty"), { recursive: true });
  failing(treeErrors({ root: empty }), /пустая папка/);
});

test("src/platform holds the crates core, resources, server and the web layer; any other folder fails", (t) => {
  const server = fixture(t, { "src/platform/server/src/lib.rs": "pub mod catalog;\n", "src/platform/server/Cargo.toml": "[package]\nname = \"app-platform\"\n" });
  assert.deepEqual(treeErrors({ root: server }), []);
  const other = fixture(t, { "src/platform/engine2/lib.rs": "pub fn x() {}\n" });
  failing(treeErrors({ root: other }), /src\/platform\/engine2: не входит в дерево/);
});

test("old folders are errors: workspace, worlds, core, infrastructure", (t) => {
  for (const old of ["shared/features/old/feature.json", "directions/ship/README.md", "core/Cargo.toml", "infrastructure/server/Cargo.toml"]) {
    const root = fixture(t, { [old]: "{}\n" });
    failing(treeErrors({ root }), new RegExp(`${old.split("/")[0]}: не входит в перечень корня`));
  }
});

test("sample 2: importing the inside of another slice fails; the public entry and contract/ pass", (t) => {
  const bad = fixture(t, {
    "src/slices/shared/a/ui/web/Internal.tsx": "export const inner = 1;\n",
    "src/slices/shared/b/ui/web/Bad.tsx": 'import { inner } from "../../../a/ui/web/Internal";\nexport default inner;\n',
  });
  assert.throws(() => validateBoundaries(["all"], { root: bad }), /импорт внутренностей чужого среза shared\/a/);
  const logic = fixture(t, { "src/slices/shared/b/ui/web/Bad.tsx": 'import "../../../a/logic/api";\n' });
  assert.throws(() => validateBoundaries(["all"], { root: logic }), /чужого среза shared\/a/);
  const good = fixture(t, {
    "src/slices/shared/b/ui/web/Good.tsx": 'import A from "../../../a/ui/web/index";\nimport type { Reading } from "../../../a/contract/shape";\nexport default A;\nexport type { Reading };\n',
  });
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: good }));
});

test("sample 6: a slice does not reach into the application; the platform comes from app_platform and only the listed modules", (t) => {
  const rust = (body) => fixture(t, { "src/slices/shared/a/logic/api.rs": body });
  for (const [what, body, pattern] of [
    ["crate::storage", "use crate::storage::Store;\n", /срез обращается к приложению: crate::storage/],
    ["crate::documents path", "fn f() { crate::documents::read_records(&[]); }\n", /срез обращается к приложению: crate::documents/],
    ["an app item", "fn f() { crate::install_catalog(); }\n", /срез обращается к приложению: crate::install_catalog/],
    ["app_server", "use app_server::x;\n", /срез обращается к приложению: app_server/],
    ["platform session internals", "use app_platform::sessions::Gate;\n", /app_platform::sessions/],
    ["platform catalog", "use app_platform::{storage::Store, catalog};\n", /app_platform::catalog/],
  ]) {
    assert.throws(() => validateBoundaries(["all"], { root: rust(body) }), pattern, what);
  }
  const good = rust("use app_platform::{documents, operations::OperationError, storage::{Store, StoreError}};\nfn f() { app_platform::work::pause_test_guard; }\n");
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: good }));
  // The platform services do not come back to the application folder.
  const back = fixture(t, { "src/app/server/src/storage.rs": "pub struct Store;\n" });
  failing(canonErrors({ root: back }), /src\/app\/server\/src\/storage\.rs: платформенный сервис сервера принадлежит src\/platform\/server/);
  // Ownership still sees a write through the platform crate path.
  const foreignWrite = fixture(t, { "src/slices/shared/a/logic/api.rs": 'fn w() { app_platform::documents::commit_as("shared/b", user, |old| old); }\n' });
  failing(canonErrors({ root: foreignWrite }), /запись в чужой ключ shared\/b/);
});

test("sample 7: the Rust rules read resolved paths — aliases, globs, groups and raw identifiers hide nothing (Neon M02 blockers 1–3)", (t) => {
  const bad = (body) => fixture(t, { "src/slices/shared/a/logic/api.rs": body });
  const rejected = [
    ["glob over the platform crate", "use app_platform::*;\nfn f() { catalog::get(); }\n", /корень app_platform/],
    ["leading :: on a forbidden module", "use ::app_platform::catalog;\nfn f() { catalog::get(); }\n", /app_platform::catalog/],
    ["alias of the platform crate", "use app_platform as p;\nfn f() { p::catalog::get(); }\n", /корень app_platform/],
    ["extern crate alias", "extern crate app_platform as p;\nfn f() { p::catalog::get(); }\n", /корень app_platform/],
    ["{self as p} alias", "use app_platform::{self as p};\nfn f() { p::catalog::get(); }\n", /корень app_platform/],
    ["alias of a forbidden module", "use app_platform::sessions as s;\nfn f() { s::Gate; }\n", /app_platform::sessions/],
    ["alias used as a path root", "use app_platform::{documents};\nuse documents as d;\nfn f() { d::x(); }\n\nuse app_platform::catalog as c;\n", /app_platform::catalog/],
    ["super inside a use group", "use super::{super::frontend};\n", /super::super:: выходит за модуль среза/],
    ["super in a nested group", "use super::{self, super::{super::y}};\n", /выходит за модуль среза/],
    ["raw platform crate name", "fn f() { r#app_platform::catalog::get(); }\n", /app_platform::catalog/],
    ["raw neighbour module", "fn f() { super::r#shared_in_b::api::handle(); }\n", /соседний срез Rust: shared_in_b/],
    ["raw include_str!", 'pub const S: &str = r#include_str!("../../b/logic/api.rs");\n', /чтение внутренностей чужого среза shared\/b/],
    ["raw #[path]", '#[r#path = "../../b/logic/api.rs"] mod stolen;\n', /путь выходит за пределы границы/],
    ["raw crate::", "fn f() { r#crate::x(); }\n".replace("r#crate", "crate"), /срез обращается к приложению: crate::x/],
  ];
  for (const [what, body, pattern] of rejected) assert.throws(() => validateBoundaries(["all"], { root: bad(body) }), pattern, what);
  const accepted = [
    ["groups of the allowed modules", "use app_platform::{storage, documents::{self, Records}, operations::OperationError};\nfn f() { documents::read_records(&[]); }\n"],
    ["a sibling module", "use super::model;\nfn f() { model::x(); }\n"],
    ["super::super from an inline module stays in the slice", "mod tests {\n    use super::super::helper;\n    use super::{super::other};\n}\n"],
    ["a field called r#type", "struct S { r#type: u8 }\nfn f(s: S) -> u8 { s.r#type }\n"],
    ["an allowed module through an alias", "use app_platform::storage as st;\nfn f() { st::Store::configured(); }\n"],
    ["a raw name that is not a platform name", "fn f() { let r#use = 1; let r#as = 2; let _ = (r#use, r#as); }\n"],
  ];
  for (const [what, body] of accepted) assert.doesNotThrow(() => validateBoundaries(["all"], { root: bad(body) }), what);
  // Writers are read from the same paths: a raw name, a rename in a nested group and a pointer are still seen.
  for (const [what, body, pattern] of [
    ["raw writer name", 'fn w() { app_platform::documents::r#commit_as("shared/b", user, |old| old); }\n', /запись в чужой ключ shared\/b/],
    ["rename in a nested group", "use app_platform::{documents::{commit_as as put}};\nfn w() { put(\"shared/b\", user, |old| old); }\n", /переименован в use/],
    ["rename of a raw writer", "use app_platform::documents::{r#commit_as as put};\n", /переименован в use/],
    ["raw resource", 'fn w() { app_platform::documents::r#resource("shared/b", RULE); }\n', /запись в чужой ключ shared\/b/],
  ]) failing(canonErrors({ root: bad(body) }), pattern, what);
  assert.deepEqual(canonErrors({ root: bad('fn w() { app_platform::documents::r#commit_as("shared/a", user, |old| old); }\n') }), []);
});

// The last directory is not an identity. Two products may each have a door.
function scopeFixture(t) {
  const doors = ["directions/dating/door", "directions/business/door"];
  const files = doors.map((id) => slice("door", id, {
    "ui/web/index.ts": 'export { default } from "./view";\n',
    "contract/events.ts": "export type Entry = { at: number };\n",
    "contract/operations.json": '{"enter":{"callers":["directions/dating/door","directions/business/door"]}}\n',
    "ui/web/looks/compact/index.tsx": "export const Compact = () => <div />;\n",
  }));
  return fixture(t, {
    ...files[0], ...files[1],
    "src/slices/shared/a/contract/operations.json": '{"enter":{"callers":["directions/dating/door","directions/business/door"]}}\n',
  });
}

test("full IDs identify paths and fixed depths, no empty direction or nested slice", t => {
  const root = scopeFixture(t);
  assert.deepEqual(canonErrors({ root }), []);
  const path = join(root, "src/slices/directions/dating/door/feature.json");
  writeFileSync(path, FEATURE("directions/business/door"));
  failing(canonErrors({ root }), /не совпадает с id/);
  writeFileSync(path, FEATURE("directions/dating/door"));
  mkdirSync(join(root, "src/slices/directions/empty"));
  failing(canonErrors({ root }), /пустая область|пустая папка/);
  rmSync(join(root, "src/slices/directions/empty"), { recursive: true });
  write(root, { "src/slices/directions/dating/door/inner/feature.json": FEATURE("directions/dating/inner") });
  failing(canonErrors({ root }), /лишний узел/);
});

test("common cannot import a direction, directions cannot import each other, public common contracts work", t => {
  const root = scopeFixture(t);
  const a = "src/slices/shared/a/ui/web/use.ts";
  const entry = "src/slices/directions/dating/door/ui/web/use.ts";
  const app = "directions/dating/door";
  for (const [file, from, spec, error] of [
    [a, "shared/a", "../../../../directions/dating/door/ui/web", /между областями/],
    [a, "shared/a", "../../../../directions/dating/door/contract/events", /между областями/],
    [entry, app, "../../../../business/door/ui/web/index", /между областями/],
    [entry, app, "../../../../../shared/a/logic/api", /импорт внутренностей/],
  ]) {
    write(root, { [file]: `export * from "${spec}";\n` });
    assert.throws(() => validateBoundaries(["all"], { root }), error);
    assert.throws(() => validateBoundaries([from], { root }), error);
    rmSync(join(root, file));
  }
  write(root, { [entry]: [
    'import View from "../../../../../shared/a/ui/web";',
    'import type { Reading } from "../../../../../shared/a/contract/shape";',
    "export type Row = Reading; export default View;",
  ].join("\n") });
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
});

test("operation and include edges observe the same scope boundary, including aliases and equal leaf names", t => {
  const root = scopeFixture(t);
  const from = "directions/dating/door";
  const call = (id) => `use app_platform::operations::call as send;
const OWNER: &str = "${id}";
fn visit() { let _ = send(OWNER, &actor, "enter", data); }
`;
  for (const [id, code] of [
    ["shared/a", call(from)],
    [from, call("directions/business/door")],
    ["shared/a", 'const P: &str = include_str!("../../../directions/dating/door/contract/operations.json");'],
  ]) {
    const file = `src/slices/${id}/logic/caller.rs`;
    write(root, { [file]: code });
    assert.throws(() => validateBoundaries(["all"], { root }), /между областями/);
    assert.throws(() => validateBoundaries([id], { root }), /между областями/);
    rmSync(join(root, file));
  }
  write(root, { [`src/slices/${from}/logic/caller.rs`]: call("shared/a") });
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
});

test("a web-server slice can be created with only an API, but an explicitly declared screen is mandatory", t => {
  const root = fixture(t);
  const run = (...args) => spawnSync(process.execPath, [generator, ...args], {cwd:root, encoding:"utf8"});
  const result = run("add", "shared/sample", "Sample", "--no-screen");
  assert.equal(result.status, 0, result.stderr);
  const base = join(root, "src/slices/shared/sample");
  const file = join(base, "feature.json");
  const meta = JSON.parse(readFileSync(file, "utf8"));
  assert.equal(meta.screen, false);
  assert.equal(existsSync(join(base, "ui")), false);
  assert.ok(existsSync(join(base, "logic/api.rs")) && existsSync(join(base, "tests/api.rs")));
  assert.deepEqual(canonErrors({ root }), []);
  assert.doesNotThrow(() => validateBoundaries(["shared/sample"], { root }));
  writeFileSync(file, JSON.stringify({ ...meta, screen: true }));
  failing(canonErrors({ root }), /нет объявленного экрана/);
  writeFileSync(file, JSON.stringify({ ...meta, screen: "false" }));
  failing(canonErrors({ root }), /true или false/);
});

test("the files a slice root may hold are the files build.rs mounts from logic/", () => {
  const build = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "../src/app/server/build.rs"), "utf8");
  const mounted = new Set([...build.matchAll(/(?:logic\.join|\bpart)\("([a-z_]+\.rs)"\)/g)].map((m) => m[1]));
  assert.deepEqual([...SLICE_ROOT_RUST_FILES].sort(), [...mounted].sort());
});

test("sample 8: the platform names no slice — no public ID or /api URL in the code of src/platform, tests aside", (t) => {
  const put = (files) => fixture(t, files);
  for (const [what, files, pattern] of [
    ["an ID in Rust", { "src/platform/server/src/x.rs": 'fn f() { let _ = "shared/crew"; }\n' }, /x\.rs:1: платформа называет срез shared\/crew/],
    ["a world ID in Rust", { "src/platform/server/src/x.rs": 'const A: &str = "directions/ship/shipyard";\n' }, /directions\/ship\/shipyard/],
    ["a URL in Rust", { "src/platform/server/src/x.rs": 'fn f() -> &\'static str { "/api/shared/providers/chat" }\n' }, /shared\/providers/],
    ["an ID in TypeScript", { "src/platform/web/x.ts": 'export const KEY = "shared/assignments";\n' }, /x\.ts:1: платформа называет срез shared\/assignments/],
    ["an ID in a template", { "src/platform/web/x.ts": "export const u = (id: string) => `/api/shared/crew/${id}`;\n" }, /shared\/crew/],
    ["a raw string in Rust", { "src/platform/server/src/x.rs": 'const A: &str = r#"shared/settings"#;\n' }, /shared\/settings/],
    ["in a module that is cfg(not(test))", { "src/platform/server/src/x.rs": '#[cfg(not(test))]\nmod m { pub const A: &str = "shared/crew"; }\n' }, /shared\/crew/],
    ["an ID in a regex literal", { "src/platform/web/x.ts": "export const W = /^\\/api\\/(?:shared\\/inbox|shared\\/crew)\\//;\n" }, /x\.ts:1: платформа называет срез shared\/inbox/],
    ["a world in a regex literal", { "src/platform/web/x.ts": "export const W = /^\\/(?:directions\\/ship\\/(?:state|log))$/;\n" }, /directions\/ship/],
    ["an ID in RegExp(string)", { "src/platform/web/x.ts": 'export const W = new RegExp("^shared\\\\/inbox\\\\/state$");\nexport const V = RegExp("directions/ship/x");\n' }, /x\.ts:1,2: платформа называет срез|shared\/inbox/],
    ["an ID in String.raw", { "src/platform/web/x.ts": "export const W = String.raw`^shared\\/crew$`;\n" }, /shared\/crew/],
    ["in a module under another cfg", { "src/platform/server/src/x.rs": '#[cfg(not(any()))]\nmod m { pub const A: &str = "shared/crew"; }\n' }, /shared\/crew/],
  ]) failing(canonErrors({ root: put(files) }), pattern, what);
  // Every line is named: two uses of one ID in a file are one error with both lines.
  failing(canonErrors({ root: put({ "src/platform/server/src/x.rs": 'const A: &str = "shared/crew";\n\nconst B: &str = "shared/crew";\n' }) }), /x\.rs:1,3: платформа называет срез shared\/crew/);
  for (const [what, files] of [
    ["a test module", { "src/platform/server/src/x.rs": '#[cfg(test)]\nmod tests { const A: &str = "shared/crew"; }\n' }],
    ["a test-support fixture module", { "src/platform/server/src/x.rs": '#[cfg(any(test, feature = "test-support"))]\npub mod testing { pub const A: &str = "shared/crew"; }\n' }],
    ["a test file", { "src/platform/web/x.test.ts": 'export const A = "shared/crew";\n' }],
    ["a tests/ folder", { "src/platform/server/tests/y.rs": 'const A: &str = "shared/crew";\n' }],
    ["a comment", { "src/platform/server/src/x.rs": "// shared/crew keeps the roster\nfn f() {}\n" }],
    ["a generic pattern that names no slice", { "src/platform/web/x.ts": "export const W = /^\\/api\\/shared\\/[\\w-]+\\/state$/; export const V = /^directions\\/[^/]+\\/[^/]+$/; export const U = new RegExp(`^${p}\\\\/state$`);\n" }],
    ["a path that is not an ID", { "src/platform/web/x.ts": 'import a from "../shared/x"; export const p = "src/slices/shared/crew/feature.json"; export const q = "./shared/web";\n' }],
  ]) assert.deepEqual(canonErrors({ root: put(files) }), [], what);
});

test("symlinks cannot carry a path past a boundary (Neon M01 BLOCKER-2: P3 and P11)", (t) => {
  const inner = { "src/slices/shared/a/ui/web/Internal.tsx": "export const inner = 1;\n" };
  // P3: a link in a's contract/ to its inside, imported by b as if it were the contract.
  const p3 = fixture(t, { ...inner, "src/slices/shared/b/ui/web/Leak.tsx": 'import { inner } from "../../../a/contract/leak";\nexport default inner;\n' });
  symlinkSync("../ui/web/Internal.tsx", join(p3, "src/slices/shared/a/contract/leak.ts"));
  assert.throws(() => validateBoundaries(["all"], { root: p3 }), /физически ведёт не в его публичную зону/);
  failing(canonErrors({ root: p3 }), /src\/slices\/shared\/a\/contract\/leak\.ts: симлинк запрещён/);
  // P11: a link in the host to a slice's inside.
  const p11 = fixture(t, inner);
  mkdirSync(join(p11, "src/app/web"), { recursive: true });
  symlinkSync("../../slices/shared/a/ui/web/Internal.tsx", join(p11, "src/app/web/leak.tsx"));
  failing(canonErrors({ root: p11 }), /src\/app\/web\/leak\.tsx: симлинк запрещён/);
  // Positive: the same files without links pass.
  const plain = fixture(t, { ...inner, "src/app/web/main.tsx": 'import A from "../../slices/shared/a/ui/web/index";\nexport default A;\n' });
  assert.deepEqual(canonErrors({ root: plain }), []);
});

test("decisions/ holds documents, never code (Neon M01 BLOCKER-5: P5)", (t) => {
  for (const name of ["evil.ts", "evil.rs", "tool.mjs", "run.sh", "gen.py"]) {
    const root = fixture(t, { [`decisions/${name}`]: "export const x = 1;\n" });
    failing(canonErrors({ root }), new RegExp(`decisions/${name.replace(".", "\\.")}: в decisions/ только документы`));
  }
  const docs = fixture(t, { "decisions/PLAN.md": "# План\n\nТекст.\n", "decisions/planning/features.json": "{\"a\":1}\n" });
  assert.deepEqual(canonErrors({ root: docs }), []);
});

test("frozen.json cannot go stale or cover more than it names (Neon M01 BLOCKER-4: P8, P10)", (t) => {
  const entry = (extra) => ({ owner: "shared/a", reason: "known", reviewBy: "2027-01-31", ...extra });
  const frozen = (...entries) => JSON.stringify({ entries });
  const read = entry({ kind: "foreign-read", file: "src/slices/shared/a/logic/api.rs", target: "shared/b" });
  const tool = entry({ kind: "tool-path", owner: "stack/art", file: "stack/art/tool.ts", target: "src/slices/shared/b/ui/web" });
  const readCode = 'pub(super) fn router() {}\nfn r() { let _ = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../slices/shared/b/ui/web/view.tsx")); }\n';
  const toolCode = 'import View from "../../src/slices/shared/b/ui/web/view";\nexport default View;\n';

  // P8: entries for files that do not exist, or whose deviation is gone, are errors.
  const missing = fixture(t, { "standard/frozen.json": frozen(entry({ kind: "foreign-read", file: "src/slices/shared/a/logic/nope.rs", target: "shared/b" }), entry({ kind: "tool-path", owner: "stack/art", file: "stack/art/nope.ts", target: "src/slices/shared/b/ui/web" })) });
  const missingErrors = canonErrors({ root: missing });
  failing(missingErrors, /nope\.rs больше нет/);
  failing(missingErrors, /nope\.ts больше нет/);
  const gone = fixture(t, { "stack/art/tool.ts": 'import A from "../../src/slices/shared/a/ui/web/index";\nexport default A;\n', "standard/frozen.json": frozen(read, tool) });
  const goneErrors = canonErrors({ root: gone });
  failing(goneErrors, /foreign-read src\/slices\/shared\/a\/logic\/api\.rs → shared\/b больше ничему не соответствует/);
  failing(goneErrors, /tool-path stack\/art\/tool\.ts → src\/slices\/shared\/b\/ui\/web больше ничему не соответствует/);

  // The deviations themselves are found: unfrozen they fail, frozen they pass, the public entry needs nothing.
  const open = fixture(t, { "src/slices/shared/a/logic/api.rs": readCode, "stack/art/tool.ts": toolCode });
  const openErrors = canonErrors({ root: open });
  failing(openErrors, /src\/slices\/shared\/a\/logic\/api\.rs: путь в чужой срез src\/slices\/shared\/b/);
  failing(openErrors, /stack\/art\/tool\.ts: инструмент импортирует внутренности среза src\/slices\/shared\/b\/ui\/web\/view/);
  const covered = fixture(t, { "src/slices/shared/a/logic/api.rs": readCode, "stack/art/tool.ts": toolCode, "standard/frozen.json": frozen(read, tool) });
  assert.deepEqual(canonErrors({ root: covered }), []);
  const viaEntry = fixture(t, { "stack/art/tool.ts": 'import A from "../../src/slices/shared/a/ui/web";\nimport B from "../../src/slices/shared/a/ui/web/index";\nexport { A, B };\n' });
  assert.deepEqual(canonErrors({ root: viaEntry }), [], "the public entry, as a folder or as index, is not a tool-path deviation");
  const wrongFile = fixture(t, { "src/slices/shared/a/logic/api.rs": readCode, "standard/frozen.json": frozen({ ...read, file: "src/slices/shared/a/logic/other.rs" }) });
  failing(canonErrors({ root: wrongFile }), /путь в чужой срез/);

  // P10: the frozen read matches by the path from the root, the exact file and the target slice only.
  const entries = [{ kind: "foreign-read", file: "src/slices/shared/machines/logic/delegation.rs", target: "shared/providers" }];
  assert.equal(isFrozenRead(entries, "src/slices/shared/machines/logic/delegation.rs", "src/slices/shared/providers/ui/web/client.ts"), true);
  assert.equal(isFrozenRead(entries, "src/slices/shared/machines/logic/api.rs", "src/slices/shared/providers/ui/web/client.ts"), false);
  assert.equal(isFrozenRead(entries, "src/slices/shared/machines/logic/delegation.rs", "src/slices/shared/providers-x/ui/web/client.ts"), false);
  assert.equal(isFrozenRead(entries, "src/slices/shared/machines/logic/delegation.rs", "src/slices/shared/crew/ui/web/client.ts"), false);
});

test("a document link that leads nowhere fails; web links, anchors, code and existing files pass (Neon M01 stream 1)", (t) => {
  const broken = fixture(t, { "decisions/slices/crew/SOURCE.md": "# Источник\n\n[MIT](../../../shared/features/crew/LICENSE.txt)\n" });
  failing(canonErrors({ root: broken }), /decisions\/slices\/crew\/SOURCE\.md:3: ссылка ведёт в несуществующий путь: \.\.\/\.\.\/\.\.\/shared/);
  const outside = fixture(t, { "README.md": "# fixture\n\n[up](../elsewhere.md)\n" });
  failing(canonErrors({ root: outside }), /README\.md:3: ссылка ведёт в несуществующий путь/);
  const fine = fixture(t, {
    "src/slices/shared/a/ui/web/LICENSE.txt": "MIT\n",
    "decisions/slices/a/SOURCE.md": [
      "# Источник", "", "[MIT](../../../src/slices/shared/a/ui/web/LICENSE.txt) · [сайт](https://example.org) · [раздел](#источник)",
      "", "`[код](../nowhere.md)`", "", "```md", "[пример](../../nowhere.md)", "```", "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: fine }), []);
});

test("a document naming a folder of the tree before the move fails; another project's tree passes (Neon M01 D2)", (t) => {
  for (const old of ["worlds/ship/features/assembly", "workspace/features/crew", "infrastructure/server", "`infrastructure/kit/build-kit.sh`"]) {
    const root = fixture(t, { "decisions/note.md": `# Заметка\n\nСекции строятся в ${old}.\n` });
    failing(canonErrors({ root }), /decisions\/note\.md:3: старый путь до переноса/);
  }
  const fine = fixture(t, { "decisions/note.md": "# Заметка\n\nСекции строятся в src/slices/directions/ship/assembly. В V2: `v2/launch/infrastructure/plan/providers.json`, `infrastructure/b04-client`.\n" });
  assert.deepEqual(canonErrors({ root: fine }), []);
});

test("a document naming a moved file of the old public/ or core/ root fails; other public/ and core/ paths pass (Neon M02 stream 3 §5.2)", (t) => {
  const moved = {
    "src/platform/web/public/licenses/v2-LICENSE.txt": "MIT\n",
    "src/platform/core/src/access.rs": "pub fn a() {}\n",
  };
  for (const old of ["`public/licenses/v2-LICENSE.txt`", "public/licenses/", "core/src/access.rs"]) {
    const root = fixture(t, { ...moved, "decisions/note.md": `# Заметка\n\nЛицензия лежит в ${old}.\n` });
    failing(canonErrors({ root }), /decisions\/note\.md:3: старый путь до переноса/);
  }
  const fine = fixture(t, {
    ...moved,
    "decisions/note.md": [
      "# Заметка", "",
      "Лицензия лежит в `src/platform/web/public/licenses/v2-LICENSE.txt`, доступ — в src/platform/core/src/access.rs.",
      "В V2: `public/index.html`, `core/engine/loop.go` (там этих файлов у нас нет).", "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: fine }), []);
});

test("sample 3: writing a record owned by another slice fails; own key, reads and frozen entries pass", (t) => {
  const foreign = fixture(t, { "src/slices/shared/a/logic/api.rs": 'use crate::documents;\nfn w() { documents::commit_as("shared/b", user, |old| old); }\n' });
  failing(canonErrors({ root: foreign }), /запись в чужой ключ shared\/b/);

  const viaConst = fixture(t, { "src/slices/shared/a/logic/api.rs": 'const OTHER: &str = "shared/b";\nfn w() { crate::documents::commit_as(OTHER, user, |old| old); }\n' });
  failing(canonErrors({ root: viaConst }), /запись в чужой ключ shared\/b/);

  const dynamicKey = fixture(t, { "src/slices/shared/a/logic/api.rs": "fn w(key: &'static str) { crate::documents::commit_as(key, user, |old| old); }\n" });
  failing(canonErrors({ root: dynamicKey }), /не задан литералом или константой/);

  // Hidden writers (Neon M01 BLOCKER-1): a glob import, a renamed import, a module alias and a function pointer.
  const hidden = [
    ["glob import", 'use crate::documents::*;\nfn w() { commit_as("shared/b", user, |old| old); }\n', /запись в чужой ключ shared\/b/],
    ["renamed import", 'use crate::documents::commit_as as write_foreign;\nfn w() { write_foreign("shared/b", user, |old| old); }\n', /переименован в use/],
    ["renamed in a group", 'use crate::documents::{read_records, resource as res};\nfn w() { res("shared/b"); }\n', /переименован в use/],
    ["module alias", 'use crate::documents as d;\nfn w() { d::commit_as("shared/b", user, |old| old); }\n', /запись в чужой ключ shared\/b/],
    ["function pointer", 'fn w() { let f = crate::documents::commit_as; f("shared/b", user, |old| old); }\n', /взят как значение/],
  ];
  for (const [name, rs] of hidden) {
    const root = fixture(t, { "src/slices/shared/a/logic/api.rs": rs });
    const errors = canonErrors({ root });
    assert.ok(errors.some((e) => e.includes("shared/a: logic/api.rs")), `expected the write to be caught: ${name}\n${errors.join("\n")}`);
    failing(errors, hidden.find(([n]) => n === name)[2]);
  }
  const ownViaGlob = fixture(t, { "src/slices/shared/a/logic/api.rs": 'use crate::documents::*;\nfn w() { commit_as("shared/a", user, |old| old); }\n' });
  assert.deepEqual(canonErrors({ root: ownViaGlob }), []);

  const own = fixture(t, {
    "src/slices/shared/a/logic/api.rs": 'const KEY: &str = "shared/a";\nfn w() { crate::documents::commit_as(KEY, user, |old| old); let _ = crate::documents::read_records(&["shared/b"]); }\n',
  });
  assert.deepEqual(canonErrors({ root: own }), []);

  const frozenWrite = 'fn w() { crate::documents::commit_as("shared/b", user, |old| old); }\n';
  const frozen = fixture(t, {
    "src/slices/shared/a/logic/api.rs": frozenWrite,
    "standard/frozen.json": JSON.stringify({ entries: [{ kind: "foreign-write", owner: "shared/a", key: "shared/b", file: "api.rs", reason: "known", reviewBy: "2027-01-31" }] }),
  });
  assert.deepEqual(canonErrors({ root: frozen }), []);
  // A frozen entry that no longer matches anything is itself an error: the list only shrinks.
  const stale = fixture(t, {
    "standard/frozen.json": JSON.stringify({ entries: [{ kind: "foreign-write", owner: "shared/a", key: "shared/b", file: "api.rs", reason: "known", reviewBy: "2027-01-31" }] }),
  });
  failing(canonErrors({ root: stale }), /больше ничему не соответствует/);
  const incomplete = fixture(t, { "standard/frozen.json": JSON.stringify({ entries: [{ kind: "foreign-write", owner: "shared/a" }] }) });
  assert.throws(() => canonErrors({ root: incomplete }), /нет полей/);

  // ARCH-1: Store::write_json, SliceStore binding (for_slice/open_private_slice), UFCS, constants, dynamic paths, platform files, renames.
  const ownStore = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      'const OWN_PATH: &str = "state/a.json";',
      "fn ok(store: &app_platform::storage::Store) {",
      "  let s = store.for_slice(SLICE_ID).unwrap();",
      "  let _ = s.write_json(OWN_PATH, &1);",
      '  let _ = s.write_json("state/a.sealed.json", &1);',
      '  let dyn_path = format!("a/{}.json", "item");',
      "  let _ = s.write_json(&dyn_path, &1);",
      "}",
      "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: ownStore }), []);

  const ownPrivate = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      'const PATH: &str = "links.json";',
      "fn ok(root: &std::path::Path) {",
      "  let s = app_platform::storage::Store::open_private_slice(SLICE_ID, root, 1024).unwrap();",
      "  let _ = s.write_json(PATH, &1);",
      "}",
      "",
    ].join("\n"),
    "src/slices/shared/a/logic/transport.rs": 'pub const PATH: &str = "/api/shared/a/inbound";\n',
  });
  assert.deepEqual(canonErrors({ root: ownPrivate }), [], "local const PATH overrides sibling module const PATH");

  const storeViolations = [
    ["method write_json foreign literal", 'fn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json("state/b.json", &1); }\n', /запись в чужой или служебный путь state\/b\.json/],
    ["method write_json platform state/project.json", 'fn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json("state/project.json", &1); }\n', /запись в чужой или служебный путь state\/project\.json/],
    ["method write_json const foreign", 'const TARGET: &\'static str = "state/b.json";\nfn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json(TARGET, &1); }\n', /запись в чужой или служебный путь state\/b\.json/],
    ["raw Store::write_json UFCS", 'fn w(s: &app_platform::storage::Store) { let _ = Store::write_json(s, "state/b.json", &1); }\n', /непривязанный вызов Store::write_json/],
    ["raw Store::configured().write_json", 'fn w() { let _ = Store::configured().write_json("state/a.json", &1); }\n', /непривязанный вызов Store::write_json/],
    ["SliceStore::write_json UFCS foreign", 'fn w(s: &app_platform::storage::SliceStore) { let _ = SliceStore::write_json(s, "state/b.json", &1); }\n', /запись в чужой или служебный путь state\/b\.json/],
    ["dynamic write_json without binding", 'fn w(s: &app_platform::storage::SliceStore) { let p = format!("state/{}.json", "b"); let _ = s.write_json(&p, &1); }\n', /динамическая запись write_json.*без привязки/],
    ["for_slice foreign owner", 'fn w(s: &app_platform::storage::Store) { let _ = s.for_slice("shared/b"); }\n', /запись в чужой ключ shared\/b/],
    ["Store::for_slice UFCS foreign owner", 'fn w(s: &app_platform::storage::Store) { let _ = Store::for_slice(s, "shared/b"); }\n', /запись в чужой ключ shared\/b/],
    ["for_slice dynamic owner", 'fn w(s: &app_platform::storage::Store, id: &str) { let _ = s.for_slice(id); }\n', /не задан литералом или константой/],
    ["open_private_slice foreign owner", 'fn w(p: &std::path::Path) { let _ = Store::open_private_slice("shared/b", p, 1024); }\n', /запись в чужой ключ shared\/b/],
    ["renamed write_json in use", 'use app_platform::storage::SliceStore as S;\nuse fake::write_json as wj;\nfn w() { wj("state/b.json", &1); }\n', /переименован в use/],
    ["write_json taken as fn pointer", 'fn w() { let f = SliceStore::write_json; let _ = f; }\n', /взят как значение/],
    ["parenthesized foreign literal", 'fn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json(("state/b.json"), &1); }\n', /запись в чужой или служебный путь state\/b\.json/],
    ["turbofish foreign literal", 'fn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json::<u32>("state/b.json", &1); }\n', /запись в чужой или служебный путь state\/b\.json/],
    ["aliased raw Store::configured().write_json", 'use app_platform::storage::Store as S;\nfn w() { let _ = S::configured().write_json("state/a.json", &1); }\n', /непривязанный вызов Store::write_json/],
    ["aliased raw Store::write_json UFCS", 'use app_platform::storage::Store as S;\nfn w(s: &S) { let _ = S::write_json(s, "state/b.json", &1); }\n', /непривязанный вызов Store::write_json/],
    ["prod Store::new().for_slice()", 'use app_platform::storage::Store;\nfn w(p: std::path::PathBuf) { let _ = Store::new(p, 1024).for_slice("shared/a"); }\n', /поверх произвольного Store::new/],
    ["aliased prod Store::new() with for_slice", 'use app_platform::storage::Store as S;\nfn w(p: std::path::PathBuf) { let raw = S::new(p, 1024); let _ = raw.for_slice("shared/a"); }\n', /поверх произвольного Store::new/],
  ];
  for (const [name, rs, pattern] of storeViolations) {
    const root = fixture(t, { "src/slices/shared/a/logic/api.rs": rs });
    const errors = canonErrors({ root });
    assert.ok(errors.some((e) => pattern.test(e)), `expected ${pattern} for ${name}, got:\n${errors.join("\n")}`);
  }

  // Turbofish on a legitimate own write passes (not misreported as fn pointer).
  const turbofishOwn = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      "fn ok(store: &app_platform::storage::Store) {",
      '  let s = store.for_slice(SLICE_ID).unwrap();',
      '  let _ = s.write_json::<u32>("state/a.json", &1);',
      "}",
      "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: turbofishOwn }), []);

  // Ambiguous cross-file const invalidates shared value (fail-closed) while local const keeps priority.
  const ambiguousConst = fixture(t, {
    "src/slices/shared/a/logic/one.rs": 'pub const TARGET: &str = "state/a.json";\n',
    "src/slices/shared/a/logic/two.rs": 'pub const TARGET: &str = "state/b.json";\n',
    "src/slices/shared/a/logic/api.rs": "fn w(s: &app_platform::storage::SliceStore) { let _ = s.write_json(TARGET, &1); }\n",
  });
  failing(canonErrors({ root: ambiguousConst }), /динамическая запись write_json.*без привязки/);

  // Mixed binding (both for_slice and open_private_slice) allows flat private leaf while still blocking foreign/platform paths.
  const mixedBinding = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      "fn ok(store: &app_platform::storage::Store, priv_root: &std::path::Path) {",
      "  let data = store.for_slice(SLICE_ID).unwrap();",
      '  let _ = data.write_json("state/a.json", &1);',
      "  let priv_s = app_platform::storage::Store::open_private_slice(SLICE_ID, priv_root, 1024).unwrap();",
      '  let _ = priv_s.write_json("links.json", &1);',
      "}",
      "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: mixedBinding }), []);
  const mixedForeign = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      "fn bad(store: &app_platform::storage::Store, priv_root: &std::path::Path) {",
      "  let _ = store.for_slice(SLICE_ID).unwrap();",
      "  let priv_s = app_platform::storage::Store::open_private_slice(SLICE_ID, priv_root, 1024).unwrap();",
      '  let _ = priv_s.write_json("state/project.json", &1);',
      "}",
      "",
    ].join("\n"),
  });
  failing(canonErrors({ root: mixedForeign }), /запись в чужой или служебный путь state\/project\.json/);

  // Store::new inside #[cfg(test)] does not falsely trigger the production Store::new rule.
  const testOnlyNew = fixture(t, {
    "src/slices/shared/a/logic/api.rs": [
      'const SLICE_ID: &str = "shared/a";',
      "fn ok(store: &app_platform::storage::Store) { let s = store.for_slice(SLICE_ID).unwrap(); let _ = s.write_json(\"state/a.json\", &1); }",
      "#[cfg(test)]",
      "mod tests {",
      "  use super::*;",
      "  fn mk(p: std::path::PathBuf) { let _ = app_platform::storage::Store::new(p, 1024).for_slice(SLICE_ID); }",
      "}",
      "",
    ].join("\n"),
  });
  assert.deepEqual(canonErrors({ root: testOnlyNew }), []);

  // Round 03 regressions:
  // 1) #[cfg(any(test, unix))] compiles in prod and must NOT bypass ownershipErrors or platformNameErrors.
  const anyCfgBypass = fixture(t, {
    "src/slices/shared/a/logic/api.rs": '#[cfg(any(test, unix))]\nfn f(p: std::path::PathBuf) { let _ = app_platform::storage::Store::new(p, 1024).for_slice("shared/a"); }\n',
    "src/platform/server/src/bad.rs": '#[cfg(any(test, unix))]\npub fn leak() -> &\'static str { "shared/crew" }\n',
  });
  const anyCfgErrors = canonErrors({ root: anyCfgBypass });
  failing(anyCfgErrors, /поверх произвольного Store::new/);
  failing(anyCfgErrors, /платформа называет срез shared\/crew/);

  const nestedAnyInAll = fixture(t, {
    "src/platform/server/src/bad.rs": '#[cfg(all(unix, any(test, unix)))]\npub fn leak() -> &\'static str { "shared/crew" }\n',
  });
  failing(canonErrors({ root: nestedAnyInAll }), /платформа называет срез shared\/crew/);

  const prodFeatureAny = fixture(t, {
    "src/platform/server/src/bad.rs": '#[cfg(any(test, feature = "prod"))]\npub fn leak() -> &\'static str { "shared/crew" }\n',
  });
  failing(canonErrors({ root: prodFeatureAny }), /платформа называет срез shared\/crew/);

  const allTestPlatform = fixture(t, {
    "src/platform/server/src/ok.rs": '#[cfg(all(test, unix))]\nfn helper() -> &\'static str { "shared/crew" }\n',
  });
  assert.deepEqual(canonErrors({ root: allTestPlatform }), []);

  // 2) Two-file bypass: Store::new in logic/helper.rs + for_slice in logic/api.rs must fail.
  const twoFileCustomStore = fixture(t, {
    "src/slices/shared/a/logic/helper.rs": "pub fn make(p: std::path::PathBuf) -> app_platform::storage::Store { app_platform::storage::Store::new(p, 1024) }\n",
    "src/slices/shared/a/logic/api.rs": 'const SLICE_ID: &str = "shared/a";\nfn f(p: std::path::PathBuf) { let _ = helper::make(p).for_slice(SLICE_ID); }\n',
  });
  failing(canonErrors({ root: twoFileCustomStore }), /поверх произвольного Store::new/);

  const collision = fixture(t, {
    "src/slices/shared/ship-a/feature.json": JSON.stringify({ id: "shared/ship-a", title: "Ship A", acceptance: ["ok"] }),
    "src/slices/shared/ship-a/logic/api.rs": "pub(super) fn router() {}\n",
    "src/slices/shared/ship-a/ui/web/view.tsx": "export default function V() { return null; }\n",
    "src/slices/shared/ship-a/tests/view.test.tsx": "export const ok = true;\n",
    ...slice("a", "directions/ship/a"),
  });
  failing(canonErrors({ root: collision }), /префикс хранилища «ship-a» совпадает/);
});

test("sample 4: removing or flipping a field of contract/ fails; adding a field passes", (t) => {
  const root = fixture(t);
  updateLock(root);
  assert.deepEqual(contractErrors({ root }), []);
  const shape = join(root, "src/slices/shared/a/contract/shape.ts");

  writeFileSync(shape, "export interface Reading { id: string; value: number; note?: string; extra: boolean }\n");
  assert.deepEqual(contractErrors({ root }), [], "adding a field is allowed");

  writeFileSync(shape, "export interface Reading { id: string; note?: string }\n");
  failing(contractErrors({ root }), /у Reading удалено поле value/);

  writeFileSync(shape, "export interface Reading { id: string; value: number; note: string }\n");
  failing(contractErrors({ root }), /поле note стало обязательным/);

  writeFileSync(shape, "export interface Other { id: string }\n");
  failing(contractErrors({ root }), /тип Reading удалён/);

  rmSync(shape);
  failing(contractErrors({ root }), /файл контракта удалён/);
});

test("sample 4c: a field that changes its type fails; the shared web contract and arrays of plain values are locked", (t) => {
  const root = fixture(t, {
    "src/platform/web/contract.ts": "export type Feature = Readonly<{ id: string; title: string }>;\n",
    "src/slices/shared/a/contract/names.json": JSON.stringify(["x", "y"]),
  });
  updateLock(root);
  const lock = JSON.parse(readFileSync(join(root, "decisions/contracts.lock.json"), "utf8")).contracts;
  assert.deepEqual(lock["a/names.json"] ?? lock["shared/a/names.json"], { "(item)": { "(element)": "required string" } });
  assert.ok(lock["platform/web/contract.ts"], "the shared contract is locked");
  assert.deepEqual(contractErrors({ root }), []);
  const shape = join(root, "src/slices/shared/a/contract/shape.ts");
  writeFileSync(shape, "export interface Reading { id: number; value: number; note?: string }\n");
  failing(contractErrors({ root }), /у Reading поле id сменило тип: было string, стало number/);
  writeFileSync(shape, "export interface Reading { id: string; value: number; note?: string }\n");
  assert.deepEqual(contractErrors({ root }), []);
  const shared = join(root, "src/platform/web/contract.ts");
  writeFileSync(shared, "export type Feature = Readonly<{ id: number; title: string }>;\n");
  failing(contractErrors({ root }), /platform\/web\/contract\.ts: у Feature поле id сменило тип/);
  writeFileSync(shared, "export type Feature = Readonly<{ id: string; title: string; extra?: boolean }>;\n");
  assert.deepEqual(contractErrors({ root }), [], "adding a field is allowed");
  writeFileSync(join(root, "src/slices/shared/a/contract/names.json"), JSON.stringify([1, 2]));
  failing(contractErrors({ root }), /сменило тип: было string, стало number/);
});

test("sample 4b: removing a field from the records of a JSON array contract fails", (t) => {
  const records = (extra) => JSON.stringify([{ id: "x", group: "g", en: ["a"], ...extra }, { id: "y", group: "g", en: ["b"], ...extra }]);
  const root = fixture(t, { "src/slices/shared/a/contract/catalog.json": records({ ru: ["а"] }) });
  updateLock(root);
  assert.deepEqual(contractErrors({ root }), []);
  const file = join(root, "src/slices/shared/a/contract/catalog.json");
  writeFileSync(file, records({ ru: ["а"], extra: 1 }));
  assert.deepEqual(contractErrors({ root }), [], "adding a field is allowed");
  writeFileSync(file, records({}));
  failing(contractErrors({ root }), /\(item\)|у \(item\) удалено поле ru/);
});

test("sample 5: two branches green on their own, red merged", (t) => {
  const root = fixture(t);
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: root, encoding: "utf8" });
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "-m", "base");
  assert.doesNotThrow(() => validateMerged("main", { root }), "a branch merged with itself is the base, which is green");

  // One branch retires the public entry of slice a (nobody imports it yet), the other starts to import it.
  git("checkout", "-q", "-b", "retire", "main");
  rmSync(join(root, "src/slices/shared/a/ui/web/index.ts"));
  git("add", "-A");
  git("commit", "-q", "-m", "retire the entry of a");
  assert.deepEqual(canonErrors({ root }), []);
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }), "green on its own");

  git("checkout", "-q", "-b", "reader", "main");
  write(root, { "src/slices/shared/b/ui/web/Read.tsx": 'import A from "../../../a/ui/web/index";\nexport default A;\n' });
  git("add", "-A");
  git("commit", "-q", "-m", "b reads the entry of a");
  assert.deepEqual(canonErrors({ root }), []);
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }), "green on its own");

  // The merge is textually clean, and only the merged version shows the break.
  assert.throws(() => validateMerged("retire", { root }), /публичного входа чужого среза shared\/a нет/);
  const workingTree = git("status", "--porcelain");
  assert.equal(workingTree, "", "the merged check leaves the working tree alone");
});

test("the generator writes only the canonical path, passes the canon, and leaves no trace outside its copy", (t) => {
  const root = fixture(t);
  const before = readFileSync(fileURLToPath(new URL("../package.json", import.meta.url)), "utf8");
  const run = (...args) => spawnSync(process.execPath, [generator, ...args], { cwd: root, encoding: "utf8", timeout: 20_000 });
  const added = run("add", "shared/gamma", "Gamma");
  assert.equal(added.status, 0, added.stderr);
  for (const file of ["feature.json", "logic/api.rs", "ui/web/view.tsx", "tests/view.test.tsx"]) {
    assert.ok(existsSync(join(root, "src/slices/shared/gamma", file)), file);
  }
  assert.deepEqual(Object.keys(JSON.parse(readFileSync(join(root, "src/slices/shared/gamma/feature.json"), "utf8"))).slice(0, 1), ["id"]);
  assert.ok(!existsSync(join(root, "shared")) && !existsSync(join(root, "directions")));
  assert.deepEqual(canonErrors({ root }), []);
  assert.equal(run("add", "directions/ship/gamma").status, 0, "the full ID distinguishes the two folders");
  assert.ok(existsSync(join(root, "src/slices/directions/ship/gamma/feature.json")));
  assert.equal(run("add", "directions/ship/gamma").status, 1);
  assert.equal(readFileSync(fileURLToPath(new URL("../package.json", import.meta.url)), "utf8"), before);
  const probe = mkdtempSync(join(tmpdir(), "plan-"));
  t.after(() => rmSync(probe, { recursive: true, force: true }));
  const plan = spawnSync(process.execPath, [generator, "plan", "-"], { cwd: probe, input: JSON.stringify([{ id: "shared/zeta", title: "Z", acceptance: ["ok"] }]), encoding: "utf8" });
  assert.equal(plan.status, 0, plan.stderr);
  assert.ok(!existsSync(join(probe, "src")), "plan writes nothing");
});

test("the real repository passes the canon checks", () => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  assert.deepEqual(canonErrors({ root }), []);
  assert.ok(existsSync(join(root, "standard/VERSION")));
});

test("a local-only .env.example cannot satisfy the same documentation link in a clean clone", (t) => {
  const root = fixture(t, {
    ".gitignore": ".env.*\n",
    "stack/README.md": "[example](local/.env.example)\n",
    "stack/local/.env.example": "HOST=\n",
    "stack/local/info.md": "Local connection\n",
  });
  const git = (...args) => execFileSync("git", ["-c", "user.name=test", "-c", "user.email=t@t", ...args], { cwd: root });
  git("init", "-q");
  git("add", "-A");
  git("commit", "-qm", "incomplete");
  failing(treeErrors({ root }), /stack\/local\/\.env\.example.*gitignore/i);
  assert.throws(() => validateClean({ root }), /\.env\.example/);
  writeFileSync(join(root, ".gitignore"), ".env.*\n!.env.example\n");
  git("add", "-A");
  git("commit", "-qm", "complete");
  assert.deepEqual(treeErrors({ root }), []);
  assert.doesNotThrow(() => validateClean({ root }));
});

test("direct infrastructure in production code fails on a reference, including aliases and grouped imports", (t) => {
  const root = fixture(t);
  const check = (body) => {
    write(root, { "src/slices/shared/a/logic/raw.rs": body });
    validateBoundaries(["shared/a"], { root });
  };
  for (const statement of [
    "let _: deadpool_postgres::Pool = pool;",
    "let _ = tokio_postgres::connect(dsn, tls);",
    "use sqlx::{postgres::PgPool as Pool}; let _ = Pool::connect(s);",
    "extern crate rusqlite as other; let _ = other::Connection::open(path);",
    'std::fs::write("/tmp/x", b"x");',
    "use std::fs as disk; disk::write(path, bytes);",
    "use std::{self as sys}; sys::fs::File::create(file);",
    "use tokio::fs::{OpenOptions as Options}; let opt = Options::new();",
    "use std::env as runtime; let secret = runtime::var(secret_key);",
    'let _ = std::env::var("RELAY_SECRET");',
    'let _ = option_env!("RELAY_SECRET");',
    "let _ = std::env::vars_os();",
    "use app_platform::test_support::MemoryBus;",
  ]) {
    assert.throws(() => check("pub fn route() { " + statement + " }"), /платформ|недопустимое|настро|хранилищ|драйвер/, statement);
  }
  assert.doesNotThrow(() => check([
    "pub fn route() { let _ = app_platform::storage::Store::configured(); }",
    'const VERSION: &str = env!("CARGO_PKG_VERSION");',
    '#[cfg(test)] mod tests { use std::fs; fn check() { fs::write("/tmp/example", "fixture"); } }',
    '// std::env::var("EXAMPLE")',
    'const EXAMPLE: &str = "std::fs::write";',
  ].join("\n")));
  check("pub fn route() {}");
  for (const js of ["process.env.SECRET", "process['env'][name]", "import.meta.env.EXTERNAL_KEY"]) {
    write(root, {"src/slices/shared/a/ui/web/ambient.ts": "export const key = " + js + ";\n"});
    assert.throws(() => validateBoundaries(["shared/a"], { root }), /платформ|настро/, js);
  }
});

test("the platform may expose a test double only under a test-only compilation guard", (t) => {
  const root = fixture(t);
  const expose = (prefix) => {
    write(root, { "src/platform/server/src/lib.rs": prefix + "pub mod test_support;\n" });
    return canonErrors({ root });
  };
  failing(expose(""), /test_support/);
  failing(expose("#[cfg(any(test,unix))]\n"), /test_support/);
  assert.deepEqual(expose("#[cfg(test)]\n"), []);
});

test("a slice or direction called tests cannot pass off production code as fixtures", (t) => {
  for (const id of ["shared/tests", "directions/tests/mail"]) {
    const root = fixture(t, slice("mail", id, {
      "tests/files.rs": 'fn fixture() { std::fs::write("test", b""); }',
      "logic/files.rs": 'fn load() { std::fs::read("runtime"); }',
      "ui/web/list.ts": 'export const mode = process.env.RELAY_SECRET;',
    }));
    const check = () => validateBoundaries([id], { root });
    assert.throws(check, /файлы в обход/);
    rmSync(join(root, "src/slices", id, "logic/files.rs"));
    assert.throws(check, /чтение настройки/);
    rmSync(join(root, "src/slices", id, "ui/web/list.ts"));
    assert.doesNotThrow(check);
  }
});

test("A3 checks a slice against unchanged owners, the worktree, and committed source independently", (t) => {
  const code = [
    "fn total(values: &[usize]) -> usize {",
    "    let mut sum = 0;",
    "    let mut count = 0;",
    "    for value in values {",
    "        if *value > 0 {",
    "            sum += *value;",
    "            if count > 5 {",
    "                sum += count;",
    "            }",
    "            count += 1;",
    "        }",
    "    }",
    "    sum + count",
    "}", "",
  ].join("\n");
  const tests = "#[cfg(test)]\nmod checks {\n" + code + "}\n";
  const dest = "src/slices/shared/b/logic/fold.rs";
  const root = fixture(t, {
    "src/slices/shared/a/logic/fold.rs": code,
    "src/slices/shared/a/logic/same.rs": code + "\n",
    "src/slices/shared/b/tests/fold.rs": code,
    [dest]: tests,
  });
  const git = (...args) => execFileSync("git", ["-c", "user.name=test", "-c", "user.email=t@t", ...args], { cwd: root });
  const save = () => { git("add", "-A"); git("commit", "-qm", "snapshot"); };
  git("init", "-q");
  save();
  assert.doesNotThrow(() => validateCanon({ root }));
  write(root, { [dest]: tests + code.replaceAll("sum", "acc").replace("total", "tally") });
  for (const ids of [undefined, ["shared/a"], ["shared/b"]]) {
    assert.throws(() => validateCanon({ root, ids }), /дублирует/);
  }
  assert.doesNotThrow(() => validateClean({ root }));
  save();
  write(root, { [dest]: tests });
  assert.doesNotThrow(() => validateCanon({ root }));
  assert.throws(() => validateClean({ root }), /дублирует/);
});
