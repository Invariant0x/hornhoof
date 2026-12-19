import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { select } from "./affected.mjs";
import { directory } from "./slices.mjs";

const cli = fileURLToPath(new URL("./feature.mjs", import.meta.url));
const first = { id: "workspace/a", title: "A", acceptance: ["A works"] };
const second = { ...first, id: "worlds/demo/b", title: "B" };

function sandbox(t) {
  const cwd = mkdtempSync(join(tmpdir(), "slices-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  writeFileSync(join(cwd, "project.json"), JSON.stringify({ project_id: "p-fixture-1a2b3c", title: "Fixture", owner: "captain", kind: "web-server", targets: ["web", "server"] }));
  const run = (action, tasks) => spawnSync(process.execPath, [cli, action, "-"], {
    cwd, encoding: "utf8", input: JSON.stringify(tasks), timeout: 5000,
  });
  return { cwd, run };
}

test("ID validation excludes path traversal and ambiguous names", () => {
  // Without a moved slice on disk, the canonical place is src/slices/<last segment>.
  assert.equal(directory("worlds/a-2/b3", "/nonexistent"), "src/slices/b3");
  for (const id of ["workspace/", "workspace/../x", "worlds/abc", "workspace/1",
      "workspace/x--y", "workspace/foo-", "workspace/" + "a".repeat(49)]) {
    assert.throws(() => directory(id));
  }
});

test("plan is read-only, respects dependencies and applies disjoint tasks once", t => {
  const { cwd, run } = sandbox(t);
  const third = { ...first, id: "workspace/c", after: [first.id, second.id] };
  const tasks = [third, second, first];
  const preview = run("plan", tasks);
  assert.equal(preview.status, 0, preview.stderr);
  assert.match(preview.stdout, /Этап 1 · параллельно: 2[\s\S]*Этап 2 · параллельно: 1/);
  assert.ok(!existsSync(join(cwd, "src")));
  const applied = run("apply", tasks);
  assert.equal(applied.status, 0, applied.stderr);
  for (const task of tasks) {
    const dir = join(cwd, "src/slices", task.id.split("/").at(-1));
    const meta = JSON.parse(readFileSync(join(dir, "feature.json")));
    assert.deepEqual(Object.keys(meta)[0], "id");
    assert.equal(meta.id, task.id);
    assert.equal(meta.title, task.title);
    assert.deepEqual(meta.acceptance, task.acceptance);
    for (const path of ["ui/web/view.tsx", "tests/view.test.tsx", "logic/api.rs"]) assert.ok(existsSync(join(dir, path)));
  }
  assert.equal(run("apply", tasks).status, 1);
});

test("the same folder name under two scopes is refused", t => {
  const { cwd, run } = sandbox(t);
  assert.equal(run("apply", [first, { ...second, id: "worlds/demo/a" }]).status, 1);
  assert.ok(!existsSync(join(cwd, "src")));
});

test("invalid batch fails before any writes", t => {
  const { cwd, run } = sandbox(t);
  for (const tasks of [
    [first, first],
    [first, { ...second, after: ["workspace/missing"] }],
    [first, { ...second, acceptance: [] }],
    [{ ...first, after: [second.id] }, { ...second, after: [first.id] }],
  ]) {
    assert.equal(run("apply", tasks).status, 1);
    assert.ok(!existsSync(join(cwd, "src")));
  }
});

test("changed files select distinct slices, shared or deleted code widens the check", () => {
  const ids = { a: first.id, b: second.id };
  const read = (path) => JSON.stringify({ id: ids[String(path).split("/").at(-2)] });
  const files = ["src/slices/a/logic/api.rs", "src/slices/a/logic/model.rs", "src/slices/b/ui/web/view.tsx"];
  assert.deepEqual(select(files, () => true, read), [first.id, second.id]);
  assert.deepEqual(select(files, () => false, read), ["all"]);
  assert.deepEqual(select([...files, "src/platform/core/src/lib.rs"], () => true, read), ["all"]);
  assert.deepEqual(select(["README.md", "decisions/PLAN.md"]), []);
  // A slice without a readable passport widens the check; old folders are not slices any more.
  assert.deepEqual(select(["src/slices/b/logic/api.rs"], () => true, () => { throw new Error("no passport"); }), ["all"]);
  assert.deepEqual(select(["workspace/features/a/api.rs"], () => true, read), ["all"]);
});
