import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

// `build.rs` writes `routes.rs` with absolute paths to the slices of ITS tree. Two trees with one `Cargo.lock` share a
// build unit, and cargo reruns the script by modification time: a tree whose files are older than the last run of
// another tree used to take that tree's `routes.rs` and compile its slices without a word. Here: two copies of the
// tree, the first built, the second built over its output with old files.

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const sampleId = "directions/ship/sound";

function copyTree(target) {
  for (const name of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo"]) {
    if (existsSync(join(root, name))) cpSync(join(root, name), join(target, name), { recursive: true });
  }
  // Only what the Rust build reads: no web code, no node_modules, nothing large.
  const skip = (path) => {
    const rel = relative(root, path).split(sep).join("/");
    // Include the ancestors of the selected slice. The copier never visits a skipped directory.
    if (rel.startsWith("src/slices/")) {
      const sample = `src/slices/${sampleId}`;
      if (sample.startsWith(rel + "/") || rel === sample) return false;
      if (!rel.startsWith(sample + "/")) return true;
      if (rel.startsWith(sample + "/ui/")) {
        return rel !== sample + "/ui/web" && rel !== sample + "/ui/web/view.tsx";
      }
    }
    if (rel === "src/platform/web" || rel === "src/app/web" || rel.includes("node_modules")) return true;
    return statSync(path).isFile() && statSync(path).size > 2_000_000;
  };
  cpSync(join(root, "src"), join(target, "src"), { recursive: true, filter: (path) => !skip(path) });
}

function age(dir) {
  const past = new Date("2001-01-01T00:00:00Z");
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) age(path);
    utimesSync(path, past, past);
  }
}

function build(cwd, env) {
  const result = spawnSync(
    "cargo",
    ["test", "--locked", "-p", "app-server", "--no-run", "--message-format=json"],
    { cwd, env: { ...process.env, CARGO_INCREMENTAL: "0", ...env }, encoding: "utf8", maxBuffer: 1 << 28 },
  );
  const lines = result.stdout.split("\n").filter(Boolean).map((line) => {
    try { return JSON.parse(line); } catch { return null; }
  }).filter(Boolean);
  const errors = lines.filter((m) => m.reason === "compiler-message" && m.message?.level === "error").map((m) => m.message.rendered).join("\n");
  const script = [...lines].reverse().find((m) => m.reason === "build-script-executed" && m.package_id?.includes("app-server"));
  return { ok: result.status === 0, errors: errors + result.stderr, outDir: script?.out_dir };
}

test("a tree never compiles the slices of another tree (routes.rs names the tree it was made for)", (t) => {
  const base = mkdtempSync(join(tmpdir(), "build-guard-"));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const [first, second] = [join(base, "first"), join(base, "second")];
  for (const dir of [first, second]) copyTree(dir);
  const shared = { CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? join(root, "target"), APP_SLICE: sampleId };

  const built = build(first, shared);
  assert.ok(built.ok, `the first tree builds: ${built.errors}`);
  const foreign = readFileSync(join(built.outDir, "routes.rs"), "utf8");
  assert.ok(foreign.includes(first), "routes.rs of the first tree names the first tree");
  age(second);
  const own = build(second, shared);
  assert.ok(own.ok, `the second tree builds: ${own.errors}`);

  // The state cargo leaves when it does not rerun the script of the second tree: the file of the first tree is in the
  // output folder. (Whether cargo reruns it depends on modification times and on the paths it recorded; here the state
  // itself is made, so the control does not depend on them.)
  writeFileSync(join(own.outDir, "routes.rs"), foreign);
  const stale = build(second, shared);
  assert.ok(!stale.ok, "the build of the second tree compiled the slices of the first tree without a word");
  assert.match(stale.errors, /routes\.rs сгенерирован для другого дерева/, stale.errors);
  assert.ok(stale.errors.includes(first), "the message names the tree routes.rs was made for");

  // With the name of the tree cargo reruns the script by itself, and routes.rs points to this tree alone.
  const named = build(second, { ...shared, HORNHOOF_TREE: second });
  assert.ok(named.ok, `the second tree builds with its name: ${named.errors}`);
  const routes = readFileSync(join(named.outDir, "routes.rs"), "utf8");
  assert.ok(routes.includes(second) && !routes.includes(first), "routes.rs points to its own tree");
});
