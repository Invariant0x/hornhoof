import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

// M03-4: the proof run of the generator over command, web and multi, in a system of its own. The control: before the
// scenario exists (stack/m03/fixture.mjs) every test here fails (output in the report).

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const fixture = await import("./fixture.mjs").catch(() => ({}));
const leftovers = () => readdirSync(tmpdir()).filter((name) => name.startsWith("m03-fixture-"));

test("two runs give the same hashes of the trees and the same text", async () => {
  const first = await fixture.runFixture({ repo: REPO });
  const second = await fixture.runFixture({ repo: REPO });
  assert.deepEqual(Object.keys(first.trees), ["command", "web", "multi", "multi+android"]);
  assert.deepEqual(first.trees, second.trees);
  assert.equal(first.text, second.text);
  for (const hash of Object.values(first.trees)) assert.match(hash, /^[0-9a-f]{64}$/);
});

test("the scenario writes nothing into the real system and leaves no folder behind", async () => {
  const sentinel = mkdtempSync(join(tmpdir(), "m03-sentinel-"));
  const before = leftovers();
  const saved = process.env.CANON_SYSTEM_DIR;
  process.env.CANON_SYSTEM_DIR = sentinel;
  try { await fixture.runFixture({ repo: REPO }); } finally { if (saved === undefined) delete process.env.CANON_SYSTEM_DIR; else process.env.CANON_SYSTEM_DIR = saved; }
  assert.deepEqual(readdirSync(sentinel), [], "the real <system> is untouched");
  assert.deepEqual(leftovers(), before, "the temporary system and roots are removed");
  rmSync(sentinel, { recursive: true, force: true });
});

test("each kind: the same bytes on a repeat, nothing superfluous, canon-check says trial", async () => {
  const { results } = await fixture.runFixture({ repo: REPO });
  for (const kind of ["command", "web", "multi"]) {
    const r = results[kind];
    assert.equal(r.repeatSameRoot, "same", `${kind}: a repeat in the same root changes nothing`);
    assert.equal(r.repeatOtherRoot, "same", `${kind}: a second root differs only by the project id`);
    assert.deepEqual(r.superfluous, [], `${kind}: no empty files, empty folders, unused branches`);
    assert.equal(r.canonErrors.length, 0);
    assert.equal(r.verdict, "trial", `${kind}: without an approval of the release only a trial`);
  }
});

test("multi: one engine and the slice place-object, three UI branches", async () => {
  const { results } = await fixture.runFixture({ repo: REPO });
  const tree = results.multi.files;
  for (const path of ["src/platform/engine/contract/engine.json", "src/platform/engine/core/geometry.ts", "src/platform/engine/assets/objects.json", "src/platform/engine/tests/geometry.test.ts",
    "src/slices/shared/place-object/logic/place.ts", "src/slices/shared/place-object/ui/web/view.tsx", "src/slices/shared/place-object/ui/ios/PlaceView.swift", "src/slices/shared/place-object/ui/android/PlaceScreen.kt"]) {
    assert.ok(tree.includes(path), `${path} is generated`);
  }
  assert.deepEqual(tree.filter((p) => p.startsWith("src/platform/engine/targets/")).map((p) => p.split("/")[4]).filter((v, i, a) => a.indexOf(v) === i), ["android", "ios", "web"]);
});

test("add-target: only the nodes of the new target change", async () => {
  const { results } = await fixture.runFixture({ repo: REPO });
  const added = results.multi.addAndroid;
  assert.ok(added.created.length > 0 && added.created.every((p) => /android/i.test(p) || p === "project.json"), `new: ${added.created}`);
  assert.deepEqual(added.removed, []);
  assert.deepEqual(added.changed, ["project.json"], "the only file that changes is the list of targets");
});

test("a UI branch of a target the project does not have is an error of the canon itself", async () => {
  const { results } = await fixture.runFixture({ repo: REPO });
  const negative = results.multi.negative;
  assert.ok(negative.errors.length > 0, "the canon names the ui/ios branch without a target ios");
  assert.ok(negative.errors.some((e) => /ios/.test(e)), negative.errors.join(" | "));
});

test("the report says plainly whether the canon named the stray branch", async () => {
  const { text, results } = await fixture.runFixture({ repo: REPO });
  const named = results.multi.negative.errors.length > 0;
  assert.ok(text.includes(named ? "канон отвечает" : "канон молчит"));
});

test("the report keeps the three levels apart", async () => {
  const { text } = await fixture.runFixture({ repo: REPO });
  assert.match(text, /дерево и границы — проверено/);
  assert.match(text, /нативная сборка — не проверено в этом сценарии/);
  assert.match(text, /generator-e2e-6415ceb\.txt/);
  assert.match(text, /устройство — не проверено/);
  assert.ok(!text.includes(tmpdir()), "no temporary paths in the report");
  assert.ok(!/p-[a-z-]+-[0-9a-f]{6}/.test(text), "no random project ids in the report");
});

test("an empty file and an empty folder are found", () => {
  const root = mkdtempSync(join(tmpdir(), "m03-probe-"));
  try {
    mkdirSync(join(root, "a/b"), { recursive: true });
    const found = fixture.findSuperfluous?.(root, { targets: [] }) ?? [];
    assert.ok(found.some((line) => /a\/b/.test(line)), found.join());
  } finally { rmSync(root, { recursive: true, force: true }); }
});
