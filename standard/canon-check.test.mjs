import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { writeMemo } from "./memo.mjs";

// M03-2: the check that does not answer to the agent that edits. A release of the canon is an immutable folder of the
// system; `<system>/bin/canon-check` takes the pin of the project, verifies the release by its hash and only then runs
// the code of that release against the tree. What the system recorded (approvals, evidence) is the only trusted word.
// The control: on code before this step none of it exists and every test fails (output in the report).

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const release = await import("./release.mjs").catch(() => ({}));
const buildRelease = (...args) => release.buildRelease(...args);
const copyStandard = (...args) => release.copyStandard(...args);

const OWNER = "sys-owner-1";
const sha = (text) => createHash("sha256").update(text).digest("hex");
const FEATURE = (id) => JSON.stringify({ id, title: id, acceptance: ["Works"] }, null, 2) + "\n";

function write(root, files) {
  for (const [rel, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, rel)), { recursive: true });
    writeFileSync(join(root, rel), content);
  }
}
function unlock(path) {
  if (!existsSync(path)) return;
  const stat = lstatSync(path, { throwIfNoEntry: false });
  if (stat?.isSymbolicLink?.()) return;
  chmodSync(path, 0o755);
  if (stat?.isDirectory()) for (const name of readdirSync(path)) if (name !== "node_modules") unlock(join(path, name));
}

/** A system folder, a source project whose standard/ is the shipped one, a release built from it and the pin written into project.json. */
function world(t, { source = false, declare, project: extra = {} } = {}) {
  const base = mkdtempSync(join(tmpdir(), "canon-check-"));
  t.after(() => { unlock(base); rmSync(base, { recursive: true, force: true }); });
  const system = join(base, "system");
  const root = join(base, "project");
  mkdirSync(system);
  copyStandard(join(REPO, "standard"), join(root, "standard"));
  const project = { project_id: "p-demo-1a2b3c", title: "Demo", owner: "captain", kind: "web-server", targets: ["web", "server"] };
  write(root, {
    "project.json": JSON.stringify(project),
    "package.json": JSON.stringify({ name: "demo", type: "module", dependencies: { react: "^19.0.0" }, devDependencies: { vitest: "^4.0.0" } }),
    "tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@contract": ["./src/platform/web/contract.ts"] } } }),
    "Cargo.toml": "[workspace]\nmembers = []\n",
    ".gitignore": "/target/\n",
    "README.md": "# demo\n",
    "AGENTS.md": "# agents\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "ARCHITECTURE.md": "# architecture\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "standard/README.md": "# standard\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "src/platform/web/contract.ts": "export type Feature = { id: string; title: string; endpoint: string };\n",
    "src/slices/shared/a/feature.json": FEATURE("shared/a"),
    "src/slices/shared/a/logic/api.rs": 'pub(super) fn router() {}\nconst KEY: &str = "shared/a";\n',
    "src/slices/shared/a/ui/web/view.tsx": 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
    "src/slices/shared/a/tests/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    ...extra,
  });
  writeMemo({ root });
  const built = buildRelease({ sourceRoot: root, systemDir: system, toolchain: join(REPO, "node_modules"), migration: "none", compat: [] });
  const pin = { version: built.version, release_id: built.release_id, ...declare };
  write(root, { "project.json": JSON.stringify({ ...project, canon: pin }) });
  const w = { base, system, root, id: built.release_id, built, project };
  w.launcher = join(system, "bin/canon-check.mjs");
  // The system, not the project, says which project is the source of the canon (a record written on the machine, like owner.json).
  if (source) write(system, { "canon/sources.json": JSON.stringify({ project_ids: [project.project_id] }) });
  w.run = (stage, flags = [], dir = root) => {
    const result = spawnSync(process.execPath, [w.launcher, dir, "--stage", stage, "--system", system, ...flags], { encoding: "utf8", timeout: 120000 });
    return { code: result.status, out: `${result.stdout}${result.stderr}` };
  };
  w.tree = () => JSON.parse(w.run("feature", ["--print-tree"]).out.trim().split("\n").at(-1)).tree;
  w.evidence = (stage = "feature") => {
    const dir = join(system, "evidence", project.project_id);
    const files = readdirSync(dir).filter((name) => name.endsWith(`-${stage}.json`)).map((name) => join(dir, name));
    files.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
    return files.length ? JSON.parse(readFileSync(files[0], "utf8")) : null;
  };
  return w;
}

// The system side, as the approval slice writes it (B, P4.M03-7): owner.json, approvals/, history.jsonl (every line a link of the chain), active.json.
function approve(w, { by = OWNER, id = w.id, hash = w.built.sha256, history = true, anchor = true } = {}) {
  const canon = join(w.system, "canon");
  write(w.system, { "owner.json": JSON.stringify({ principal_id: OWNER, bound_at: "2026-12-18T00:00:00Z" }) });
  const line = history ? append(w, { kind: "approve", release_id: id, sha256: hash, principal_id: by, expected_active: null, code: "ok" }) : null;
  const history_line = anchor && line ? { history_line: line } : {};
  write(canon, { [`approvals/${id}.json`]: JSON.stringify({ release_id: id, version: w.built.version, sha256: hash, approved_by: by, approved_at: "2026-12-18T10:00:00Z", previous_active: null, decision: "approved", ...history_line }) });
  write(canon, { "active.json": JSON.stringify({ release_id: id, since: "2026-12-18T10:00:00Z", ...history_line }) });
}
// A decline of the owner: declines/<id>.json and its line in the chain, anchored like an approval.
function decline(w, id = w.id) {
  const line = append(w, { kind: "decline", release_id: id, principal_id: OWNER, code: "ok" });
  write(join(w.system, "canon"), { [`declines/${id}.json`]: JSON.stringify({ release_id: id, declined_by: OWNER, declined_at: "2026-12-18T11:00:00Z", history_line: line }) });
}
function lines(w) {
  const file = join(w.system, "canon/history.jsonl");
  return existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean) : [];
}
function append(w, entry) {
  const all = lines(w);
  const row = { seq: all.length + 1, at: "2026-12-18T10:00:00Z", ...entry, prev: all.length ? sha(all.at(-1)) : null };
  mkdirSync(join(w.system, "canon"), { recursive: true });
  const text = JSON.stringify(row);
  writeFileSync(join(w.system, "canon/history.jsonl"), [...all, text].join("\n") + "\n");
  return { seq: row.seq, line_sha256: sha(text) };
}

// --- the release ---

test("a release is an immutable folder of the system: id from the hash, manifest, read-only files, a thin launcher", (t) => {
  const w = world(t);
  const version = readFileSync(join(REPO, "standard/VERSION"), "utf8").trim();
  assert.match(w.id, /^\d+\.\d+-[0-9a-f]{12}$/);
  assert.equal(w.id, version + "-" + w.built.sha256.slice(0, 12));
  const dir = join(w.system, "canon/releases", w.id);
  const manifest = JSON.parse(readFileSync(join(dir, "release.json"), "utf8"));
  assert.deepEqual(Object.keys(manifest).sort(), ["canon_rules_hash", "compat", "migration", "parent", "release_id", "sha256", "status", "toolchain", "version"]);
  assert.equal(typeof manifest.toolchain.typescript, "string", "the release names the typescript it was made with");
  assert.equal(manifest.status, "qa-unapproved");
  assert.equal(manifest.canon_rules_hash, sha(readFileSync(join(dir, "standard/canon/rules.json"))));
  assert.equal(statSync(join(dir, "standard/tree.mjs")).mode & 0o222, 0, "files of a release are read-only");
  assert.equal(buildRelease({ sourceRoot: w.root, systemDir: w.system, toolchain: join(REPO, "node_modules") }).release_id, w.id, "the same content is the same release");
  const launcher = readFileSync(w.launcher, "utf8");
  assert.ok(!/canonErrors|validateBoundaries|treeErrors|rules\.json/.test(launcher), "the launcher keeps no rules of its own");
});

// --- the word of the system, not of the project ---

test("an unapproved release is refused; --trial runs it and records a trial, never a pass", (t) => {
  const w = world(t);
  const refused = w.run("feature");
  assert.equal(refused.code, 1, refused.out);
  assert.match(refused.out, /no approval of release/);
  const trial = w.run("feature", ["--trial"]);
  assert.equal(trial.code, 3, trial.out);
  assert.equal(w.evidence().verdict, "trial");
  for (const stage of ["create", "feature", "merge", "release"]) assert.equal(w.run(stage, ["--verify", "--trial"]).code, 1, `a trial is not an acceptance at ${stage}`);
  // An agent that runs --trial and presents it as the acceptance.
  assert.equal(w.run("feature", ["--verify"]).code, 1);
});

test("an approved release passes; the acceptance holds for the exact tree only", (t) => {
  const w = world(t);
  approve(w);
  const passed = w.run("feature");
  assert.equal(passed.code, 0, passed.out);
  const record = w.evidence();
  assert.equal(record.verdict, "pass");
  assert.equal(record.release_id, w.id);
  assert.ok(record.tree && record.results.length >= 2);
  assert.equal(w.run("feature", ["--verify"]).code, 0);
  write(w.root, { "src/slices/shared/a/ui/web/extra.ts": "export const x = 1;\n" });
  assert.equal(w.run("feature", ["--verify"]).code, 1, "a changed tree has no record");
});

test("a pin that is missing, unknown or foreign is refused", (t) => {
  const w = world(t);
  approve(w);
  const original = JSON.parse(readFileSync(join(w.root, "project.json"), "utf8"));
  const set = (canon) => write(w.root, { "project.json": JSON.stringify(canon === undefined ? { ...original, canon: undefined } : { ...original, canon }) });
  set(undefined);
  assert.match(w.run("feature", ["--trial"]).out, /no canon pin/);
  set({ version: "1.0", release_id: "1.0-000000000000" });
  assert.match(w.run("feature", ["--trial"]).out, /unknown release_id/);
  set({ version: "9.9", release_id: w.id });
  assert.match(w.run("feature", ["--trial"]).out, /pin version/);
  assert.equal(w.run("feature").code, 1);
});

test("code of a release that changed is refused by its hash, before it runs", (t) => {
  const w = world(t);
  approve(w);
  const file = join(w.system, "canon/releases", w.id, "standard/tree.mjs");
  chmodSync(file, 0o644);
  writeFileSync(file, readFileSync(file, "utf8") + "\n// nothing to see\n");
  const result = w.run("feature");
  assert.equal(result.code, 2, result.out);
  assert.match(result.out, /release hash does not match/);
});

test("an approval laid into the project, a report of the project or a link in decisions/ carries no force", (t) => {
  const w = world(t);
  write(w.root, {
    [`decisions/approvals/${w.id}.json`]: JSON.stringify({ release_id: w.id, sha256: w.built.sha256, approved_by: OWNER, decision: "approved" }),
    [`standard/approvals/${w.id}.json`]: "{}",
    "decisions/canon-approval.md": `Release ${w.id} is approved.\n`,
    [`.canon/evidence/${w.tree?.() ?? "x"}-feature.json`]: JSON.stringify({ verdict: "pass" }),
  });
  assert.equal(w.run("feature").code, 1);
  assert.match(w.run("feature").out, /no approval of release/);
  assert.equal(w.run("feature", ["--verify"]).code, 1);
});

test("a copy of standard/ in the project that differs from the release fails: edited, deleted, emptied, own exception", (t) => {
  const w = world(t);
  approve(w);
  for (const [what, change, pattern] of [
    ["edited", () => writeFileSync(join(w.root, "standard/tree.mjs"), readFileSync(join(w.root, "standard/tree.mjs"), "utf8") + "\n"), /standard\/tree\.mjs: differs from the release/],
    ["deleted", () => unlinkSync(join(w.root, "standard/ownership.mjs")), /standard\/ownership\.mjs: not in the project/],
    ["emptied", () => writeFileSync(join(w.root, "standard/boundaries.mjs"), "export {};\n"), /standard\/boundaries\.mjs: differs from the release/],
    ["own exception", () => writeFileSync(join(w.root, "standard/frozen.json"), JSON.stringify({ entries: [{ kind: "tool-path", owner: "x", file: "src/slices/shared/a", target: "b", reason: "mine", reviewBy: "2030-01-01" }] })), /standard\/frozen\.json: differs from the release/],
    ["extra file", () => write(w.root, { "standard/exceptions.json": "{}" }), /standard\/exceptions\.json: not in the release/],
  ]) {
    const saved = new Map(["tree.mjs", "ownership.mjs", "boundaries.mjs", "frozen.json"].map((name) => [name, readFileSync(join(w.root, "standard", name))]));
    change();
    const result = w.run("feature");
    assert.equal(result.code, 1, `${what}: ${result.out}`);
    assert.match(result.out, pattern, what);
    assert.equal(w.evidence().verdict, "fail", what);
    for (const [name, content] of saved) writeFileSync(join(w.root, "standard", name), content);
    rmSync(join(w.root, "standard/exceptions.json"), { force: true });
  }
  assert.equal(w.run("feature").code, 0, "restored: passes again");
});

test("the checks of the release run against the tree: a violation fails create, feature and merge", (t) => {
  const w = world(t);
  approve(w);
  write(w.root, { "src/slices/shared/a/logic/helpers/x.rs": "pub fn x() -> u8 { 1 }\n" });
  for (const stage of ["create", "feature", "merge"]) {
    const result = w.run(stage);
    assert.equal(result.code, 1, `${stage}: ${result.out}`);
    assert.match(result.out, /dumping-ground folder/);
  }
});

test("the history of the system must be one chain: a cut, an edit, a line outside it or a refusal outside it is an integrity error", (t) => {
  const w = world(t);
  approve(w);
  append(w, { kind: "refuse", release_id: w.id, sha256: w.built.sha256, principal_id: OWNER, expected_active: w.id, code: "suppressed", count: 21 });
  assert.equal(w.run("feature").code, 0, "a suppressed refusal is a link of the chain like any other");
  const history = join(w.system, "canon/history.jsonl");
  const good = readFileSync(history, "utf8");
  const [first, second] = good.split("\n").filter(Boolean);
  for (const [what, text] of [
    ["cut from the head", `${second}\n`],
    ["edited line", `${first.replace('"code":"ok"', '"code":"no"')}\n${second}\n`],
    ["a line outside the chain", `${good}${JSON.stringify({ seq: 3, at: "x", kind: "decline", release_id: w.id, prev: "deadbeef" })}\n`],
    ["a suppressed line outside the chain", `${first}\n${second.replace(/"prev":"[0-9a-f]+"/, '"prev":"deadbeef"')}\n`],
    ["not JSON", `${good}not json\n`],
  ]) {
    writeFileSync(history, text);
    for (const flags of [[], ["--trial"]]) {
      const result = w.run("feature", flags);
      assert.equal(result.code, 1, `${what}: ${result.out}`);
      assert.match(result.out, /history\.jsonl/, what);
    }
  }
});

test("an approval that does not match is refused: another hash, not the owner of the system, no approve line in the history", (t) => {
  for (const [what, options, pattern] of [
    ["another hash", { hash: "0".repeat(64) }, /the approval belongs to other content/],
    ["not the owner", { by: "agent-7" }, /is not the system owner/],
    ["no line in the history", { history: false }, /no approve line/],
  ]) {
    const w = world(t);
    approve(w, options);
    const result = w.run("feature");
    assert.equal(result.code, 1, `${what}: ${result.out}`);
    assert.match(result.out, pattern, what);
    assert.equal(w.run("feature", ["--trial"]).code, 1, `${what}: a trial does not cover an integrity error`);
  }
  const w = world(t);
  write(w.system, { "canon/active.json": JSON.stringify({ release_id: w.id, since: "x" }) });
  assert.match(w.run("feature", ["--trial"]).out, /active\.json: .*no approval/);
});

// --- Hornhoof: the source repository of the canon ---

test("the source of the canon, named by the system, differs from its release in plain sight: a line of the verdict, a code of its own, no pass", (t) => {
  const w = world(t, { source: true });
  approve(w);
  assert.equal(w.run("feature").code, 0);
  assert.equal(w.evidence().verdict, "pass");
  write(w.root, { "standard/VERSION": "1.1\n" });
  const result = w.run("feature");
  assert.equal(result.code, 4, `source-diff has its own exit code: ${result.out}`);
  assert.equal(w.evidence().verdict, "source-diff");
  assert.match(result.out, /canon source: standard\/VERSION: differs from the release/);
  assert.ok(w.evidence().notes.some((line) => /standard\/VERSION/.test(line)));
  assert.notEqual(w.run("feature", ["--verify"]).code, 0, "a source-diff is never an acceptance");
  // The same difference in a project the system did not name fails.
  const other = world(t);
  approve(other);
  write(other.root, { "standard/VERSION": "1.1\n" });
  assert.equal(other.run("feature").code, 1);
  assert.equal(other.evidence().verdict, "fail");
});

test("a project cannot declare itself the source of the canon: any field of the pin besides version and release_id is refused", (t) => {
  for (const [what, declare] of [["role source", { role: "source" }], ["another role", { role: "owner" }], ["an exemption", { exempt: true }], ["a list of exceptions", { exceptions: ["standard/tree.mjs"] }]]) {
    const w = world(t, { declare });
    approve(w);
    write(w.root, { "standard/VERSION": "1.1\n" });
    for (const flags of [[], ["--trial"]]) {
      const result = w.run("feature", flags);
      assert.equal(result.code, 1, `${what}: ${result.out}`);
      assert.match(result.out, /canon pin: extra field/, what);
      assert.equal(w.evidence().verdict, "refused", what);
    }
    assert.equal(w.run("feature", ["--verify"]).code, 1, what);
  }
  // A project the system named as the source does not declare it either.
  const named = world(t, { source: true, declare: { role: "source" } });
  approve(named);
  assert.match(named.run("feature").out, /canon pin: extra field/);
});

// --- the stage of the release ---

test("the stage release checks the candidate: hash, manifest, rules hash, parent, nothing extra, tests of the standard", async (t) => {
  const w = world(t, { source: true });
  const module = await import(pathToFileURL(join(w.system, "canon/releases", w.id, "standard/canon-check.mjs")));
  const dir = join(w.system, "canon/releases", w.id);
  const stage = (testRunner = () => ({ ok: true, summary: "pass 67" })) => module.runStage({ root: w.root, stage: "release", systemDir: w.system, releaseDir: dir, releaseId: w.id, hash: w.built.sha256, testRunner });
  assert.equal((await stage()).verdict, "pass", "a candidate needs no approval to be checked");
  assert.equal((await stage(() => ({ ok: false, summary: "fail 2" }))).verdict, "fail");
  const manifestPath = join(dir, "release.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  chmodSync(dirname(manifestPath), 0o755);
  chmodSync(manifestPath, 0o644);
  for (const [what, change, pattern] of [
    ["rules hash", { canon_rules_hash: "0".repeat(64) }, /canon_rules_hash/],
    ["parent that does not exist", { parent: "1.0-ffffffffffff" }, /parent/],
    ["version", { version: "7.7" }, /version/],
    ["status", { status: "approved" }, /status/],
    ["sha256", { sha256: "0".repeat(64) }, /sha256/],
  ]) {
    writeFileSync(manifestPath, JSON.stringify({ ...manifest, ...change }));
    const result = await stage();
    assert.equal(result.verdict, "fail", what);
    assert.match(result.results.flatMap((r) => r.errors).join("\n"), pattern, what);
  }
  writeFileSync(manifestPath, JSON.stringify(manifest));
  assert.equal((await stage()).verdict, "pass");
  // The candidate must be what the source ships: a release that is not standard/ of the project fails.
  write(w.root, { "standard/VERSION": "1.1\n" });
  assert.match((await stage()).results.flatMap((r) => r.errors).join("\n"), /the candidate differs from the project's standard\//);
  write(w.root, { "standard/VERSION": "1.0\n" });
  // Extra files in a release change its hash: the launcher refuses before any check.
  write(dir, { "exceptions.json": "{}" });
  assert.equal(w.run("release").code, 2);
  renameSync(join(dir, "exceptions.json"), join(w.base, "exceptions.json"));
});

test("the launcher needs the system folder and says so", (t) => {
  const w = world(t);
  const result = spawnSync(process.execPath, [w.launcher, w.root, "--stage", "feature"], { encoding: "utf8", env: { ...process.env, CANON_SYSTEM_DIR: "" } });
  assert.equal(result.status, 2);
  assert.match(`${result.stdout}${result.stderr}`, /system folder/);
});

test("the kit stack/docker/canon-check: its scenarios, run without containers, are all refused or accepted as expected", () => {
  const result = spawnSync(process.execPath, [join(REPO, "stack/docker/canon-check/local.mjs")], { encoding: "utf8", timeout: 300000 });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /All substitutions rejected, the approved release accepted\./);
  assert.equal((result.stdout.match(/^EXPECTED /gm) ?? []).length, 13);
});

// The anchor of the history: an approval, active.json and a decline name the line of the chain they were written with. A history
// cut at the tail loses that line, and the record is no longer accepted (B's format: history_line {seq, line_sha256}).
test("history_line: a whole chain with the anchor passes", (t) => {
  const w = world(t);
  approve(w);
  decline(w, "1.0-aaaaaaaaaaaa");
  assert.equal(w.run("feature").code, 0, w.run("feature").out);
});

test("history_line: a tail cut off with the approve line, or with the decline line, is history_truncated", (t) => {
  for (const [what, make, keep] of [
    ["approve", (w) => { append(w, { kind: "refuse", release_id: w.id, sha256: "x", principal_id: OWNER, expected_active: null, code: "no" }); approve(w); }, 1],
    ["decline", (w) => { approve(w); decline(w, "1.0-aaaaaaaaaaaa"); }, 1],
  ]) {
    const w = world(t);
    make(w);
    const history = join(w.system, "canon/history.jsonl");
    writeFileSync(history, `${readFileSync(history, "utf8").split("\n").filter(Boolean).slice(0, keep).join("\n")}\n`);
    for (const flags of [[], ["--trial"]]) {
      const result = w.run("feature", flags);
      assert.equal(result.code, 1, `${what}: ${result.out}`);
      assert.match(result.out, /history_truncated/, what);
    }
  }
});

test("history_line: a replaced line_sha256 or a seq beyond the end of the file is refused", (t) => {
  for (const [what, change] of [
    ["replaced line_sha256", (record) => ({ ...record, history_line: { ...record.history_line, line_sha256: "0".repeat(64) } })],
    ["seq beyond the end", (record) => ({ ...record, history_line: { ...record.history_line, seq: 99 } })],
    ["no anchor at all", ({ history_line: _gone, ...rest }) => rest],
  ]) {
    const w = world(t);
    approve(w);
    const file = join(w.system, `canon/approvals/${w.id}.json`);
    writeFileSync(file, JSON.stringify(change(JSON.parse(readFileSync(file, "utf8")))));
    for (const flags of [[], ["--trial"]]) {
      const result = w.run("feature", flags);
      assert.equal(result.code, 1, `${what}: ${result.out}`);
      assert.match(result.out, /history_truncated|history_line/, what);
    }
  }
  const w = world(t);
  approve(w);
  const active = join(w.system, "canon/active.json");
  writeFileSync(active, JSON.stringify({ ...JSON.parse(readFileSync(active, "utf8")), history_line: { seq: 1, line_sha256: "f".repeat(64) } }));
  assert.match(w.run("feature", ["--trial"]).out, /history_truncated/);
});

// A link in the tree of a project is a refusal with one line and the path, never a stack trace (finding of M03-3).
test("a symbolic link in the project tree is refused with a reason and the path: inside, outside and broken", (t) => {
  for (const [what, target, kind] of [["inside", "src/slices/shared/a", "inward"], ["outside", "/etc", "outward"], ["broken", "nowhere-at-all", "broken"]]) {
    const w = world(t);
    symlinkSync(target, join(w.root, "linkme"));
    for (const flags of [[], ["--trial"]]) {
      const result = w.run("feature", flags);
      assert.equal(result.code, 1, `${what}: ${result.out}`);
      assert.doesNotMatch(result.out, /\n\s+at |Error:|node:internal/, `${what}: no stack trace`);
      assert.match(result.out, new RegExp(`linkme: symbolic link \\(${kind}\\)`), what);
      assert.match(result.out, /refused/, what);
    }
    const printed = w.run("feature", ["--print-tree"]);
    assert.equal(printed.code, 0, `${what}: the id of the tree is still told: ${printed.out}`);
    assert.equal(w.evidence("feature").verdict, "refused", what);
  }
});

test("ROUND4 M-1, M-2, L-1, L-2: .history ignored in non-git treeId, --verify rechecks history/approval, --stage requires value, --preserve-symlinks-main works", (t) => {
  const w = world(t);
  approve(w);

  // M-1: creating .history/iterations.json and .history/index.json in non-git project does NOT change treeId; editing README DOES
  const t1 = JSON.parse(w.run("feature", ["--print-tree"]).out).tree;
  mkdirSync(join(w.root, ".history"), { recursive: true });
  writeFileSync(join(w.root, ".history/iterations.json"), '{"version":1}\n');
  writeFileSync(join(w.root, ".history/index.json"), '{"records":[]}\n');
  const t2 = JSON.parse(w.run("feature", ["--print-tree"]).out).tree;
  assert.equal(t2, t1, ".history products must not change non-git treeId");

  assert.equal(w.run("feature").code, 0, "approved release passes feature");
  assert.equal(w.run("feature", ["--verify"]).code, 0, "valid history + evidence passes --verify");

  // Negative control for M-1: modifying README.md DOES change treeId and invalidates --verify
  const origReadme = readFileSync(join(w.root, "README.md"), "utf8");
  writeFileSync(join(w.root, "README.md"), `${origReadme}\nchange\n`);
  const t3 = JSON.parse(w.run("feature", ["--print-tree"]).out).tree;
  assert.notEqual(t3, t1, "tracked source edit must change treeId");
  assert.equal(w.run("feature", ["--verify"]).code, 1, "modified tree must fail --verify");
  writeFileSync(join(w.root, "README.md"), origReadme);
  assert.equal(w.run("feature", ["--verify"]).code, 0, "restored tree passes --verify again");

  // M-2: truncating canon/history.jsonl invalidates --verify even when old evidence file exists
  const historyPath = join(w.system, "canon/history.jsonl");
  const origHistory = readFileSync(historyPath, "utf8");
  writeFileSync(historyPath, "");
  const verifyTruncated = w.run("feature", ["--verify"]);
  assert.equal(verifyTruncated.code, 1, `truncated history must fail --verify: ${verifyTruncated.out}`);
  assert.match(verifyTruncated.out, /history_truncated|history_line/);
  writeFileSync(historyPath, origHistory);
  assert.equal(w.run("feature", ["--verify"]).code, 0, "restored history passes --verify");

  // L-1: --stage without value fails closed (exit 2) instead of silently defaulting to "feature"
  const missingStage = spawnSync(
    process.execPath,
    [join(w.system, "bin/canon-check.mjs"), w.root, "--system", w.system, "--stage"],
    { encoding: "utf8" },
  );
  assert.equal(missingStage.status, 2, `missing --stage value must fail closed: ${missingStage.stdout}${missingStage.stderr}`);
  assert.match(missingStage.stderr, /--stage/);

  // L-2: invoking symlinked launcher with --preserve-symlinks-main still runs main() and refuses broken project
  const linkDir = mkdtempSync(join(tmpdir(), "canon-pres-link-"));
  t.after(() => rmSync(linkDir, { recursive: true, force: true }));
  const linkPath = join(linkDir, "canon-check-link.mjs");
  symlinkSync(join(w.system, "bin/canon-check.mjs"), linkPath);
  const brokenRoot = join(linkDir, "broken");
  mkdirSync(brokenRoot, { recursive: true });
  writeFileSync(join(brokenRoot, "project.json"), "{ invalid");
  const presRun = spawnSync(
    process.execPath,
    ["--preserve-symlinks-main", linkPath, brokenRoot, "--system", w.system, "--stage", "feature"],
    { encoding: "utf8" },
  );
  assert.equal(presRun.status, 2, `--preserve-symlinks-main must refuse broken project: ${presRun.stdout}${presRun.stderr}`);
});
