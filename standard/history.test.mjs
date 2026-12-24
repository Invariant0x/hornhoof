import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { deriveRules, loadRules, validateRules } from "./canon/rules.mjs";
import { createProject } from "./project.mjs";
import { buildRelease } from "./release.mjs";

// M03-5: the history of a project (decisions, runs, artifacts), the index that is rebuilt from the files, and who may see what.
// The control: on code before this step there is no standard/history.mjs and every test here fails (output in the report).

const HERE = dirname(fileURLToPath(import.meta.url));
const history = await import("./history.mjs").catch(() => ({}));
const sha = (data) => createHash("sha256").update(data).digest("hex");
const PROJECT = { project_id: "p-demo-1a2b3c", title: "Demo", owner: "owner-1", kind: "no-code" };

const record = (fields, body = "") => `---\n${Object.entries(fields).map(([k, v]) => `${k}: ${v}`).join("\n")}\n---\n${body}`;
const decision = (id, extra = {}) => record({
  id, status: "accepted", supersedes: "[]", reason: `Reason of ${id}`, options: "[keep, change]", approved_by: "owner-1",
  at: "2026-12-01T10:00:00Z", runs: "[]", ...extra,
}, `Narrative of ${id}.\n`);
const run = (extra = {}) => record({
  goal: "Goal of the run", executor: "agent-1", decisions: "[]", skills: "[copywriting@3]", inputs: "[brief@v2]",
  method: "Wrote two variants and kept one.", evidence: "[results/report.txt]", outcome: "done", next: "Nothing open.", at: "2026-12-02T09:00:00Z", ...extra,
});

/** A valid project of the no-code kind with two campaigns (the second changes one decision of the first), a failed run and a rejected draft. */
function project(t, { shared = false } = {}) {
  const base = mkdtempSync(join(tmpdir(), "history-"));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const root = shared ? join(base, "projects", PROJECT.project_id) : base;
  const put = (path, text) => { mkdirSync(dirname(join(root, path)), { recursive: true }); writeFileSync(join(root, path), text); };
  const offer1 = "Offer, first edition\n";
  const offer2 = "Offer, second edition\n";
  const bad = "Rejected wording\n";
  put("project.json", JSON.stringify(PROJECT));
  put("decisions/d-001.md", decision("d-001", { status: "superseded", runs: "[campaign-001]" }));
  put("decisions/d-002.md", decision("d-002", { supersedes: "[d-001]", runs: "[campaign-002]", reason: "Price changed" }));
  put("decisions/d-003.md", decision("d-003", { status: "rejected", reason: "Too aggressive" }));
  put("runs/campaign-001/README.md", run({ decisions: "[d-001]", goal: "Autumn campaign" }));
  put("runs/campaign-001/approved/offer.txt", offer1);
  put("runs/campaign-001/drafts/offer-bad.txt", bad);
  put("runs/campaign-001/results/report.txt", "Sent to nobody: dry run.\n");
  put("runs/campaign-001/artifacts.json", JSON.stringify({ artifacts: [
    { id: "a-001", path: "approved/offer.txt", sha256: sha(offer1), source: "drafts/offer-v1", state: "superseded" },
    { id: "a-002", path: "drafts/offer-bad.txt", sha256: sha(bad), source: "drafts/offer-bad", state: "rejected" },
    { id: "a-003", path: "results/report.txt", sha256: sha("Sent to nobody: dry run.\n"), source: "run", state: "approved" },
  ] }));
  put("runs/campaign-002/README.md", run({ decisions: "[d-002]", goal: "Winter campaign" }));
  put("runs/campaign-002/approved/offer.txt", offer2);
  put("runs/campaign-002/artifacts.json", JSON.stringify({ artifacts: [
    { id: "a-004", path: "approved/offer.txt", sha256: sha(offer2), source: "drafts/offer-v2", state: "approved", replaces: "a-001", decision: "d-002" },
  ] }));
  put("runs/campaign-003/README.md", run({ goal: "Spring test", outcome: "failed", method: "The list was not available.", evidence: "[]", next: "Ask for the list." }));
  put("access.json", JSON.stringify({ items: {
    "d-001": { readers: ["owner-1", "agent-1"] }, "d-002": { readers: ["owner-1", "agent-1"] }, "d-003": { readers: ["owner-1"] },
    "campaign-001": { readers: ["owner-1", "agent-1"] }, "campaign-002": { readers: ["owner-1"] }, "campaign-003": { readers: ["owner-1", "agent-1"] },
  } }));
  return { root, put, read: (path) => readFileSync(join(root, path), "utf8") };
}
const codes = (root) => history.checkHistory(root).map((e) => e.code).sort();
const only = (root, code) => history.checkHistory(root).filter((e) => e.code === code);

test("a valid project has no findings, and failed attempts and rejected options are kept and indexed", (t) => {
  const p = project(t);
  assert.deepEqual(history.checkHistory(p.root), []);
  const index = history.buildIndex(p.root);
  assert.equal(index.project_id, PROJECT.project_id);
  const byId = Object.fromEntries(index.records.map((r) => [r.id, r]));
  assert.equal(byId["campaign-003"].outcome, "failed", "a failed run is a record like any other");
  assert.equal(byId["d-003"].status, "rejected");
  assert.equal(byId["d-001"].status, "superseded");
  assert.equal(byId["a-004"].replaces, "a-001");
  assert.equal(byId["a-001"].sha256, sha("Offer, first edition\n"));
});

test("the index is rebuilt from the files alone: deleting it and building again gives the same bytes", (t) => {
  const p = project(t);
  const run1 = spawnSync("node", [join(HERE, "history.mjs"), "index", p.root, "--write"], { encoding: "utf8" });
  assert.equal(run1.status, 0, run1.stderr);
  const first = p.read(".history/index.json");
  rmSync(join(p.root, ".history"), { recursive: true });
  const run2 = spawnSync("node", [join(HERE, "history.mjs"), "index", p.root, "--write"], { encoding: "utf8" });
  assert.equal(run2.status, 0, run2.stderr);
  assert.equal(p.read(".history/index.json"), first);
  assert.equal(first, `${JSON.stringify(history.viewFor(history.buildIndex(p.root), "*"), null, 2)}\n`, "what lands on disk is what every participant may see");
});

test("a new edition is linked to the old one and the old one becomes superseded, never deleted", (t) => {
  const p = project(t);
  const byId = Object.fromEntries(history.buildIndex(p.root).records.map((r) => [r.id, r]));
  assert.deepEqual(byId["d-001"].supersededBy, ["d-002"]);
  assert.deepEqual(byId["a-001"].supersededBy, ["a-004"]);
  p.put("decisions/d-001.md", decision("d-001", { status: "accepted" }));
  assert.deepEqual(only(p.root, "unsuperseded").map((e) => e.file), ["decisions/d-002.md"], "the old decision must say it was replaced");
  p.put("decisions/d-001.md", decision("d-001", { status: "superseded" }));
  rmSync(join(p.root, "decisions/d-001.md"));
  assert.ok(only(p.root, "lost-link").length >= 1, "deleting the old decision is a lost link, not a replacement");
});

test("lost-link: a reference to something that does not exist", (t) => {
  for (const [path, text] of [
    ["decisions/d-002.md", decision("d-002", { supersedes: "[d-999]" })],
    ["runs/campaign-001/README.md", run({ decisions: "[d-404]" })],
    ["runs/campaign-001/artifacts.json", JSON.stringify({ artifacts: [{ id: "a-001", path: "approved/missing.txt", sha256: sha("x"), source: "s", state: "approved" }] })],
  ]) {
    const p = project(t);
    p.put(path, text);
    assert.ok(only(p.root, "lost-link").length >= 1, `${path}: ${codes(p.root)}`);
  }
});

test("duplicate-id: two decisions or two artifacts with the same ID", (t) => {
  const a = project(t);
  a.put("decisions/d-009.md", decision("d-001"));
  assert.ok(only(a.root, "duplicate-id").length >= 1, codes(a.root).join());
  const b = project(t);
  const file = JSON.parse(b.read("runs/campaign-002/artifacts.json"));
  file.artifacts[0].id = "a-001";
  b.put("runs/campaign-002/artifacts.json", JSON.stringify(file));
  assert.ok(only(b.root, "duplicate-id").length >= 1, codes(b.root).join());
});

test("foreign-result: a result of another project or a path that leaves the run", (t) => {
  const a = project(t);
  const file = JSON.parse(a.read("runs/campaign-002/artifacts.json"));
  file.artifacts[0].project_id = "p-other-ffffff";
  a.put("runs/campaign-002/artifacts.json", JSON.stringify(file));
  assert.ok(only(a.root, "foreign-result").length >= 1, codes(a.root).join());
  const b = project(t);
  const out = JSON.parse(b.read("runs/campaign-002/artifacts.json"));
  out.artifacts[0].path = "../../../other/approved/offer.txt";
  b.put("runs/campaign-002/artifacts.json", JSON.stringify(out));
  assert.ok(only(b.root, "foreign-result").length >= 1, codes(b.root).join());
});

test("approved-without-history: an approved file nobody recorded, changed in place, or replaced without a link", (t) => {
  const a = project(t);
  a.put("runs/campaign-002/approved/extra.txt", "Not in artifacts.json\n");
  assert.ok(only(a.root, "approved-without-history").length >= 1, codes(a.root).join());
  const b = project(t);
  b.put("runs/campaign-002/approved/offer.txt", "Edited after approval\n");
  assert.ok(only(b.root, "approved-without-history").length >= 1, codes(b.root).join());
  const c = project(t);
  const file = JSON.parse(c.read("runs/campaign-002/artifacts.json"));
  file.artifacts.push({ ...file.artifacts[0], id: "a-099", sha256: sha("Offer, second edition\n") });
  delete file.artifacts[1].replaces;
  c.put("runs/campaign-002/artifacts.json", JSON.stringify(file));
  assert.ok(only(c.root, "approved-without-history").length >= 1, `the same approved path twice, no link: ${codes(c.root)}`);
});

test("rejected-in-approved: a rejected draft, or an artifact approved under a rejected decision, cannot sit in approved/", (t) => {
  const a = project(t);
  a.put("runs/campaign-002/approved/bad.txt", "Rejected wording\n");
  assert.ok(only(a.root, "rejected-in-approved").length >= 1, codes(a.root).join());
  const b = project(t);
  const file = JSON.parse(b.read("runs/campaign-002/artifacts.json"));
  file.artifacts[0].decision = "d-003";
  b.put("runs/campaign-002/artifacts.json", JSON.stringify(file));
  assert.ok(only(b.root, "rejected-in-approved").length >= 1, codes(b.root).join());
  const c = project(t);
  c.put("decisions/d-002.md", decision("d-002", { status: "rejected", supersedes: "[d-001]", runs: "[campaign-002]" }));
  assert.ok(only(c.root, "rejected-in-approved").length >= 1, "an artifact that names a rejected decision");
});

test("unreconciled-external: an external action with an unknown outcome is not repeated without a reconciliation", (t) => {
  const p = project(t);
  p.put("runs/campaign-001/README.md", run({ decisions: "[d-001]", goal: "Autumn campaign", outcome: "unknown", external: "{action: send-newsletter, outcome: unknown}" }));
  assert.deepEqual(only(p.root, "unreconciled-external"), [], "alone it is only an open question");
  p.put("runs/campaign-002/README.md", run({ decisions: "[d-002]", goal: "Winter campaign", at: "2026-12-03T09:00:00Z", external: "{action: send-newsletter, outcome: done}" }));
  assert.ok(only(p.root, "unreconciled-external").length === 1, codes(p.root).join());
  p.put("runs/campaign-002/README.md", run({ decisions: "[d-002]", goal: "Winter campaign", at: "2026-12-03T09:00:00Z", reconciles: "campaign-001", external: "{action: send-newsletter, outcome: not-sent}" }));
  assert.deepEqual(only(p.root, "unreconciled-external"), []);
});

test("bad-record: a missing field, a status or an outcome outside the rules, an ID that is not the file's", (t) => {
  for (const [path, text] of [
    ["decisions/d-002.md", decision("d-002").replace(/reason: .*\n/, "")],
    ["decisions/d-002.md", decision("d-002", { status: "maybe" })],
    ["decisions/d-002.md", decision("d-777")],
    ["runs/campaign-003/README.md", run({ outcome: "great" })],
    ["runs/campaign-003/README.md", "no front matter at all\n"],
  ]) {
    const p = project(t);
    p.put(path, text);
    assert.ok(only(p.root, "bad-record").length >= 1, `${path}: ${codes(p.root)}`);
  }
});

test("access: whoever has no right gets nothing, not even a title, a count or the ID", (t) => {
  const p = project(t);
  const index = history.buildIndex(p.root);
  const agent = JSON.stringify(history.viewFor(index, "agent-1"));
  assert.ok(agent.includes("Autumn campaign") && agent.includes("Price changed"));
  for (const secret of ["Winter campaign", "Too aggressive", "campaign-002", "d-003", "a-004"]) assert.ok(!agent.includes(secret), `agent-1 learns «${secret}»`);
  const stranger = history.viewFor(index, "somebody-else");
  assert.deepEqual(stranger.records, []);
  assert.ok(!JSON.stringify(stranger).match(/campaign|d-00|Reason|hidden|restricted/i), "no hint that something exists");
  const owner = history.viewFor(index, "owner-1");
  assert.equal(owner.records.length, index.records.length);
  const found = history.findRecords(index, "agent-1", "newsletter winter price");
  assert.ok(!JSON.stringify(found).includes("Winter"), "a search does not look into what the asker cannot read");
});

test("access: a link to something closed is shown as closed, without its ID", (t) => {
  const p = project(t);
  const view = history.viewFor(history.buildIndex(p.root), "agent-1");
  const d2 = view.records.find((r) => r.id === "d-002");
  assert.deepEqual(d2.runs, [{ restricted: true }], "d-002 points to campaign-002, which agent-1 may not read");
});

test("access: with no access.json nothing is readable by anybody but the project owner", (t) => {
  const p = project(t);
  rmSync(join(p.root, "access.json"));
  const index = history.buildIndex(p.root);
  assert.deepEqual(history.viewFor(index, "agent-1").records, []);
  assert.equal(history.viewFor(index, PROJECT.owner).records.length, index.records.length);
});

test("the command line: index and find refuse without --as; check names a closed record only by its code", (t) => {
  const p = project(t);
  const cli = (...args) => spawnSync("node", [join(HERE, "history.mjs"), ...args], { encoding: "utf8" });
  assert.equal(cli("check", p.root).status, 0);
  assert.notEqual(cli("index", p.root).status, 0, "no whole index for an unnamed asker");
  assert.equal(cli("index", p.root).stdout, "");
  assert.notEqual(cli("find", p.root, "autumn").status, 0);
  const found = cli("find", p.root, "--as", "agent-1", "autumn");
  assert.equal(found.status, 0, found.stderr);
  assert.ok(found.stdout.includes("campaign-001") && !found.stdout.includes("campaign-002"));
  assert.ok(!cli("index", p.root, "--as", "agent-1").stdout.includes("campaign-002"));
  p.put("runs/campaign-002/approved/bad.txt", "Rejected wording\n");
  for (const args of [[], ["--as", "agent-1"], ["--as", "stranger"]]) {
    const failed = cli("check", p.root, ...args);
    assert.notEqual(failed.status, 0);
    assert.match(failed.stderr, /rejected-in-approved: закрытая запись/);
    assert.ok(!/campaign-002|bad\.txt|Winter|d-003/.test(failed.stderr), `leak for ${args.join(" ")}: ${failed.stderr}`);
  }
  assert.match(cli("check", p.root, "--as", "owner-1").stderr, /rejected-in-approved.*runs\/campaign-002\/approved\/bad\.txt/);
  p.put("runs/campaign-001/approved/extra.txt", "x\n");
  assert.match(cli("check", p.root, "--as", "agent-1").stderr, /approved-without-history.*runs\/campaign-001\/approved\/extra\.txt/, "a record the asker may read is named in full");
});

test("the index on disk holds only what everybody in the project may see; the closed part is computed on request", (t) => {
  const p = project(t);
  const access = JSON.parse(p.read("access.json"));
  access.items["d-001"].readers = ["*"];
  p.put("access.json", JSON.stringify(access));
  assert.equal(spawnSync("node", [join(HERE, "history.mjs"), "index", p.root, "--write"], { encoding: "utf8" }).status, 0);
  const disk = p.read(".history/index.json");
  assert.ok(disk.includes("d-001"));
  for (const secret of ["campaign-002", "Winter", "d-003", "Too aggressive", "a-004", "readers", "agent-1"]) assert.ok(!disk.includes(secret), `the file on disk holds «${secret}»`);
});

test("access.json at the level «separate» does not belong in a shared repository: confidential-in-shared", (t) => {
  const level = (p, value) => p.put("access.json", JSON.stringify({ level: value, items: JSON.parse(p.read("access.json")).items }));
  const shared = project(t, { shared: true });
  assert.deepEqual(only(shared.root, "confidential-in-shared"), []);
  level(shared, "separate");
  assert.equal(only(shared.root, "confidential-in-shared").length, 1, "separate rights, one folder in a shared Git");
  const own = project(t);
  level(own, "separate");
  assert.deepEqual(only(own.root, "confidential-in-shared"), [], "a root of its own may promise separate rights");
  level(shared, "tool");
  assert.deepEqual(only(shared.root, "confidential-in-shared"), []);
});

test("the honest boundary is written in the memo of the canon, word for word", () => {
  const sentence = "`access.json` ограничивает выдачу инструментом; настоящая раздельность — отдельный корень с отдельными правами";
  const star = "«*» в readers значит «любой принципал», а не только участники проекта";
  for (const file of ["AGENTS.md", "standard/README.md"]) {
    const text = readFileSync(join(HERE, "..", file), "utf8");
    assert.ok(text.includes(sentence) && text.includes(star), file);
  }
});

test("through the generator: a no-code project has no decisions/ or runs/ until the first record, then check is clean", (t) => {
  const base = mkdtempSync(join(tmpdir(), "history-gen-"));
  t.after(() => { spawnSync("chmod", ["-R", "u+w", base]); rmSync(base, { recursive: true, force: true }); });
  const systemDir = join(base, "system");
  const built = buildRelease({ sourceRoot: join(HERE, ".."), systemDir, toolchain: join(HERE, "..", "node_modules") });
  const root = join(base, "campaign");
  const { project: created } = createProject({ kind: "no-code", slug: "campaign", title: "Campaign", owner: "owner-1", targets: [], root, systemDir, releaseId: built.release_id });
  assert.deepEqual(history.checkHistory(root), []);
  assert.deepEqual(history.buildIndex(root).records, []);
  const put = (path, text) => { mkdirSync(dirname(join(root, path)), { recursive: true }); writeFileSync(join(root, path), text); };
  put("decisions/d-001.md", decision("d-001", { runs: "[first]" }));
  put("runs/first/README.md", run({ decisions: "[d-001]" }));
  assert.deepEqual(history.checkHistory(root), [], "the first record keeps the folders legal for the canon");
  put("access.json", JSON.stringify({ items: { "d-001": { readers: ["owner-1"] }, first: { readers: ["owner-1"] } } }));
  const launched = spawnSync(process.execPath, [join(systemDir, "bin/canon-check.mjs"), root, "--stage", "feature", "--trial", "--system", systemDir], { encoding: "utf8" });
  assert.equal(launched.status, 3, `${launched.stderr}${launched.stdout}`);
  assert.match(launched.stdout, /· trial ·/, "a project with history and access.json is accepted by the canon, not only by history check");
  assert.equal(history.buildIndex(root).project_id, created.project_id);
  assert.equal(history.buildIndex(root).records.length, 2);
});

// External materials: a big or sensitive file is kept outside the repository and the artifact points to it (`ref`, `version`, `sha256`).
// `check --store <dir>` resolves every ref in the store (<dir>/<path>@<version>) and compares the hash: a link alone proves nothing.
const MATERIAL = "Big material, version 2\n";
function withMaterial(t, { store = true, bytes = MATERIAL, hash = sha(MATERIAL), ref = "store:big/video.mp4" } = {}) {
  const p = project(t);
  const file = JSON.parse(p.read("runs/campaign-002/artifacts.json"));
  file.artifacts.push({ id: "a-ext", ref, version: "v2", ...(hash ? { sha256: hash } : {}), source: "external", state: "approved" });
  p.put("runs/campaign-002/artifacts.json", JSON.stringify(file));
  const dir = mkdtempSync(join(tmpdir(), "history-store-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  if (store) { mkdirSync(join(dir, "big"), { recursive: true }); writeFileSync(join(dir, "big/video.mp4@v2"), bytes); }
  return { ...p, dir };
}
const checkCli = (p, ...args) => spawnSync("node", [join(HERE, "history.mjs"), "check", p.root, ...args], { encoding: "utf8" });

test("materials: present in the store with the right hash — clean", (t) => {
  const p = withMaterial(t);
  assert.deepEqual(history.checkHistory(p.root, { store: p.dir }), []);
  const done = checkCli(p, "--store", p.dir);
  assert.equal(done.status, 0, done.stderr);
  assert.ok(!/не проверены/.test(done.stdout), "a checked material is not reported as unchecked");
});

test("materials: no file in the store is lost-material, a different content is changed-material", (t) => {
  const lost = withMaterial(t, { store: false });
  assert.deepEqual(history.checkHistory(lost.root, { store: lost.dir }).map((e) => e.code), ["lost-material"]);
  const changed = withMaterial(t, { bytes: "Substituted\n" });
  assert.deepEqual(history.checkHistory(changed.root, { store: changed.dir }).map((e) => e.code), ["changed-material"]);
  assert.match(checkCli(lost, "--store", lost.dir, "--as", "owner-1").stderr, /lost-material: runs\/campaign-002\/artifacts\.json/);
  assert.match(checkCli(lost, "--store", lost.dir).stderr, /lost-material: закрытая запись/, "an unnamed asker gets the code of a closed record, not its path");
  assert.notEqual(checkCli(changed, "--store", changed.dir).status, 0);
  assert.notEqual(checkCli(lost, "--store", lost.dir).status, 0);
});

test("materials: a ref without sha256, without a version or outside the scheme is a bad record", (t) => {
  const noHash = withMaterial(t, { hash: "" });
  assert.ok(only(noHash.root, "bad-record").some((e) => /sha256/.test(e.message)), codes(noHash.root).join());
  const noScheme = withMaterial(t, { ref: "http://example.invalid/video.mp4" });
  assert.ok(only(noScheme.root, "bad-record").some((e) => /ref/.test(e.message)));
  const climbs = withMaterial(t, { ref: "store:../outside" });
  assert.ok(only(climbs.root, "bad-record").length >= 1, "a ref cannot climb out of the store");
});

test("materials: without --store the exit is 0 but the unchecked ones are named on stdout", (t) => {
  const p = withMaterial(t, { store: false });
  const done = checkCli(p, "--as", "owner-1");
  assert.equal(done.status, 0, done.stderr);
  assert.match(done.stdout, /внешние материалы не проверены: 1/);
  assert.ok(!/не проверены/.test(checkCli(p).stdout), "the count of closed records is not told to whoever may not read them");
  const plain = project(t);
  assert.ok(!/не проверены/.test(checkCli(plain).stdout), "no refs, nothing to say");
});

test("materials: the codes are in the rules, and the scheme is one, in rules.json", () => {
  const rules = loadRules();
  assert.ok(rules.history.checks.includes("lost-material") && rules.history.checks.includes("changed-material"));
  assert.ok(rules.history.materials.refPattern && rules.history.materials.file);
  const broken = structuredClone(rules);
  broken.history.materials.refPattern = "(";
  assert.ok(validateRules(broken).some((e) => e.includes("$.history.materials.refPattern")));
  for (const file of ["AGENTS.md", "standard/README.md"]) assert.ok(/--store/.test(readFileSync(join(HERE, "..", file), "utf8")), `${file}: the memo says how to check the materials`);
});

test("the rules: the section passes its schema, and a damaged one is named; runs/ and .history/ are allowed in every kind", () => {
  const rules = loadRules();
  assert.deepEqual(validateRules(rules), []);
  const damaged = structuredClone(rules);
  damaged.history.decision.statuses = [];
  assert.ok(validateRules(damaged).some((e) => e.includes("$.history.decision.statuses")), "empty status list is named");
  const unknown = structuredClone(rules);
  unknown.history.checks.push("invented");
  const lacking = structuredClone(rules);
  lacking.history.checks = lacking.history.checks.filter((c) => c !== "confidential-in-shared");
  assert.ok(validateRules(lacking).some((e) => e.includes("confidential-in-shared")), "a code the check emits cannot be dropped");
  assert.ok(validateRules(unknown).some((e) => e.includes("$.history.checks")));
  const renamed = structuredClone(rules);
  renamed.history.dirs.runs = "journal";
  assert.ok(validateRules(renamed).some((e) => e.includes("$.history.dirs.runs") && e.includes("root")), "the runs folder must be allowed in every root set");
  const lists = structuredClone(rules);
  lists.history.run.lists.push("nothing");
  assert.ok(validateRules(lists).some((e) => e.includes("$.history.run.lists")), "a list field must be a declared field");
  const loose = structuredClone(rules);
  loose.history.idPattern = "[a-z]+";
  assert.ok(validateRules(loose).some((e) => e.includes("$.history.idPattern") && e.includes("^")), "an ID pattern without anchors lets «a/../b» through");
  const outside = structuredClone(rules);
  outside.history.access.file = "permissions.json";
  assert.ok(validateRules(outside).some((e) => e.includes("$.history.access.file") && e.includes("root")), "the access file must be allowed in the root of every kind");
  for (const kind of Object.keys(rules.kinds)) {
    const derived = deriveRules(rules, kind);
    assert.ok(derived.root.dirs.has("runs") && derived.root.dirs.has("decisions") && derived.root.files.has("access.json"), `${kind}: runs/, decisions/ and access.json are allowed at the root`);
    assert.ok(derived.root.products.has(".history"), `${kind}: .history/ is a derived folder`);
  }
});

test("ROUND4 M-8 & L-7: duplicate-id redacts closed record path/ID for guest (owner sees full), and malformed access.json reports bad-record", (t) => {
  const p = project(t);
  p.put("decisions/secret-dec.md", decision("secret-dec"));
  p.put("runs/public-run/README.md", run());
  p.put("runs/public-run/results/out.txt", "hello\n");
  p.put("runs/public-run/artifacts.json", JSON.stringify({
    artifacts: [{ id: "secret-dec", path: "runs/public-run/results/out.txt", state: "result", sha256: sha("hello\n") }],
  }));
  const access = JSON.parse(p.read("access.json"));
  access.items["secret-dec"] = { readers: ["owner-1"] };
  access.items["public-run"] = { readers: ["*"] };
  p.put("access.json", JSON.stringify(access));

  const findings = history.checkHistory(p.root);
  const index = history.buildIndex(p.root);
  const forOwner = history.redactFindings(findings, index, "owner-1").filter((f) => f.code === "duplicate-id");
  const forGuest = history.redactFindings(findings, index, "guest").filter((f) => f.code === "duplicate-id");
  assert.ok(forOwner.length >= 1);
  assert.ok(forOwner.some((f) => f.message.includes("decisions/secret-dec.md") && f.message.includes("secret-dec")));
  assert.ok(forGuest.length >= 1);
  assert.ok(forGuest.every((f) => !f.message.includes("secret-dec") && !f.message.includes("decisions/secret-dec.md")),
    `guest must not see closed decision path/ID: ${JSON.stringify(forGuest)}`);
  assert.ok(forGuest.some((f) => f.message === "конфликт с закрытой записью"));

  // L-7: malformed access.json emits bad-record while staying fail-closed for guest
  p.put("access.json", "{ broken json");
  const brokenFindings = history.checkHistory(p.root);
  assert.ok(brokenFindings.some((f) => f.code === "bad-record" && f.file === "access.json"),
    `expected bad-record for access.json: ${JSON.stringify(brokenFindings)}`);
  assert.equal(history.viewFor(history.buildIndex(p.root), "guest").records.length, 0, "malformed access.json must remain fail-closed for guest");
});
