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
    ["an unknown key", (r) => { r.nodes["web-server"].surprise = 1; }, /\$\.nodes\.web-server\.surprise: unknown key/],
    ["a kind pointing at a missing set", (r) => { r.kinds["web-server"].root = "nope"; }, /\$\.kinds\.web-server\.root: set "nope" not found in \$\.root/],
    ["a repeated entry", (r) => { r.root["web-server"].dirs.push("src"); }, /\$\.root\.web-server\.dirs\[5\]: duplicate "src"/],
    ["an empty role", (r) => { r.nodes["web-server"].places["src/app"].role = ""; }, /places\.src\/app\.role: role is empty/],
    ["a regex that does not compile", (r) => { r.nodes["web-server"].server.forbiddenRuleFiles = "("; }, /forbiddenRuleFiles: does not compile/],
    ["a document that is not a root file", (r) => { r.root["web-server"].documents.push("NOTES.md"); }, /documents: "NOTES.md" is not among files/],
    ["an upward path", (r) => { r.dependencies["web-server"].coreDir = "../core"; }, /coreDir: invalid path/],
    ["a wrong version", (r) => { r.version += 1; }, /\$\.version/],
    ["two access levels", (r) => { r.dependencies["web-server"].platformInternal.push("system"); }, /one access level/],
    ["invalid metric", (r) => { r.quality.thresholds.functionLines = 0; }, /functionLines/],
    ["test-only adapter", (r) => { r.dependencies["web-server"].platformModulesRestricted.test_support = []; }, /test module/],
    ["unEnforced copies", (r) => { r.quality.crossOwnerCopies = "ignore"; }, /copies between owners/],
    ["an unknown repeat marker", (r) => { r.nodes["web-server"].slice.nodes.ui.each = "everything"; }, /ui\.each: only "targets" is allowed/],
  ];
  for (const [what, damage, pattern] of cases) {
    const rules = clone();
    damage(rules);
    const errors = validateRules(rules);
    assert.ok(errors.some((e) => pattern.test(e)), `${what}: expected ${pattern}, got ${errors.join(" | ")}`);
  }
});

test("a project without a valid project.json has no rules: no file, bad id, no or unknown kind", (t) => {
  assert.throws(() => rulesFor(project(t)), (e) => e instanceof CanonSourceError && /project\.json: file missing; without it the canon does not know the project kind/.test(e.message) && /web-server/.test(e.message));
  assert.throws(() => rulesFor(project(t, "{")), /project\.json: not JSON/);
  assert.throws(() => rulesFor(project(t, { ...good, project_id: "demo" })), /project_id like p-<name>-<6 hex>/);
  assert.throws(() => rulesFor(project(t, { ...good, kind: undefined })), /no kind/);
  assert.throws(() => rulesFor(project(t, { ...good, kind: "hornhoof" })), /unknown kind "hornhoof" \(kinds: web-server, command, web, multi, no-code\)/);
  assert.throws(() => rulesFor(project(t, { ...good, owner: "" })), /no owner/);
  assert.deepEqual(readProject(project(t, good)).errors, []);
});
