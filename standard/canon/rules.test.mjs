import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { CanonSourceError, loadRules, readProject, rulesFor, validateRules } from "./rules.mjs";

const clone = () => structuredClone(loadRules());
const project = (t, body) => {
  const root = mkdtempSync(join(tmpdir(), "rules-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  if (body !== undefined) writeFileSync(join(root, "project.json"), typeof body === "string" ? body : JSON.stringify(body));
  return root;
};
const good = { project_id: "p-demo-1a2b3c", title: "Demo", owner: "captain", kind: "web-server", targets: ["web", "server"] };

test("the shipped rules file passes its own schema and yields the web-server kind", (t) => {
  assert.deepEqual(validateRules(loadRules()), []);
  const rules = rulesFor(project(t, good));
  assert.equal(rules.kind, "web-server");
  assert.ok(rules.srcTree.app.includes("launcher") && rules.deps.publicImports.has("#controls") && rules.root.files.has("project.json"));
  assert.ok(Object.values(rules.places).every((p) => p.role && p.place), "every role is filled");
});

test("a damaged rules file is an error that names the place", () => {
  const cases = [
    ["an unknown key", (r) => { r.nodes["web-server"].surprise = 1; }, /\$\.nodes\.web-server\.surprise: неизвестный ключ/],
    ["a kind pointing at a missing set", (r) => { r.kinds["web-server"].root = "nope"; }, /\$\.kinds\.web-server\.root: набор «nope» не найден в \$\.root/],
    ["a repeated entry", (r) => { r.root["web-server"].dirs.push("src"); }, /\$\.root\.web-server\.dirs\[5\]: повтор «src»/],
    ["an empty role", (r) => { r.nodes["web-server"].places["src/app"].role = ""; }, /places\.src\/app\.role: роль не заполнена/],
    ["a regex that does not compile", (r) => { r.nodes["web-server"].server.forbiddenRuleFiles = "("; }, /forbiddenRuleFiles: не компилируется/],
    ["a document that is not a root file", (r) => { r.root["web-server"].documents.push("NOTES.md"); }, /documents: «NOTES.md» не входит в files/],
    ["an upward path", (r) => { r.dependencies["web-server"].coreDir = "../core"; }, /coreDir: недопустимый путь/],
    ["a wrong version", (r) => { r.version += 1; }, /\$\.version/],
    ["two access levels", (r) => { r.dependencies["web-server"].platformInternal.push("storage"); }, /один уровень доступа/],
    ["invalid metric", (r) => { r.quality.thresholds.functionLines = 0; }, /functionLines/],
    ["test-only adapter", (r) => { r.dependencies["web-server"].platformModulesForSlices.push("test_support"); }, /тестов/],
    ["unEnforced copies", (r) => { r.quality.crossOwnerCopies = "ignore"; }, /копии между владельцами/],
    ["an unknown repeat marker", (r) => { r.nodes["web-server"].slice.nodes.ui.each = "everything"; }, /ui\.each: допустимо только «targets»/],
  ];
  for (const [what, damage, pattern] of cases) {
    const rules = clone();
    damage(rules);
    const errors = validateRules(rules);
    assert.ok(errors.some((e) => pattern.test(e)), `${what}: expected ${pattern}, got ${errors.join(" | ")}`);
  }
});

test("a project without a valid project.json has no rules: no file, bad id, no or unknown kind", (t) => {
  assert.throws(() => rulesFor(project(t)), (e) => e instanceof CanonSourceError && /project\.json: нет файла; без него канон не знает вид проекта/.test(e.message) && /web-server/.test(e.message));
  assert.throws(() => rulesFor(project(t, "{")), /project\.json: не JSON/);
  assert.throws(() => rulesFor(project(t, { ...good, project_id: "demo" })), /project_id вида p-<имя>-<6 hex>/);
  assert.throws(() => rulesFor(project(t, { ...good, kind: undefined })), /нет kind/);
  assert.throws(() => rulesFor(project(t, { ...good, kind: "hornhoof" })), /неизвестный kind «hornhoof» \(виды: web-server, command, web, multi, no-code\)/);
  assert.throws(() => rulesFor(project(t, { ...good, owner: "" })), /нет owner/);
  assert.deepEqual(readProject(project(t, good)).errors, []);
});
