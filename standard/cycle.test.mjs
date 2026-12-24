import { tmpdir } from "node:os";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  assertShortCycleExcludesHeavy,
  buildCheckPlan,
  isHeavyTestPath,
  toolTestFiles,
  vitestArgs,
} from "./cycle.mjs";
import { translate } from "./fixture-paths.mjs";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
const vitestBin = join(repoRoot, "node_modules/.bin/vitest");

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(translate(files))) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

test("short agent cycle plan excludes heavy balance tests, ignored Rust tests, workspace build and vite build", () => {
  const plan = buildCheckPlan(["shared/welcome"], { root: repoRoot });
  assert.doesNotThrow(() => assertShortCycleExcludesHeavy(plan));
  assert.equal(plan.appSlice, "shared/welcome");
  assert.ok(plan.vitestArgs.includes("src/slices/shared/welcome/"));
  assert.ok(plan.cargoArgs.includes("-p"));
  assert.ok(plan.cargoArgs.includes("app-server"));

  assert.equal(isHeavyTestPath("shared/features/alpha/sweep.balance.test.ts"), true);
  assert.equal(isHeavyTestPath("directions/ship/features/flight/balance/montecarlo.test.ts"), true);
  assert.equal(isHeavyTestPath("shared/features/alpha/stress.heavy.test.tsx"), true);
  assert.equal(isHeavyTestPath("shared/features/alpha/view.test.tsx"), false);

  // Negative control: full plan is rejected by short-cycle assertion
  const fullPlan = buildCheckPlan(["all"], { root: repoRoot });
  assert.throws(() => assertShortCycleExcludesHeavy(fullPlan));
});

test("Vitest short-cycle flags really skip heavy balance tests while running fast slice tests (with negative control)", (t) => {
  const stage = mkdtempSync(join(tmpdir(), "p4-cycle-"));
  t.after(() => rmSync(stage, { recursive: true, force: true }));

  symlinkSync(join(repoRoot, "node_modules"), join(stage, "node_modules"));
  writeFiles(stage, {
    "package.json": JSON.stringify({ name: "cycle-fixture", type: "module" }),
    "stack/vite.config.mjs": [
      'import { defineConfig } from "vite";',
      "export default defineConfig({",
      '  test: { include: ["src/**/*.test.{ts,tsx}"] },',
      "});",
    ].join("\n"),
    "shared/features/alpha/view.test.tsx": [
      'import { expect, test } from "vitest";',
      'test("fast unit test runs in short cycle", () => {',
      "  expect(1 + 1).toBe(2);",
      "});",
    ].join("\n"),
    "shared/features/alpha/sweep.balance.test.ts": [
      'import { test } from "vitest";',
      'test("heavy balance sweep MUST NOT run in short cycle", () => {',
      '  throw new Error("HEAVY_BALANCE_EXECUTED");',
      "});",
    ].join("\n"),
    "shared/features/alpha/balance/montecarlo.test.ts": [
      'import { test } from "vitest";',
      'test("balance directory suite MUST NOT run in short cycle", () => {',
      '  throw new Error("BALANCE_DIR_EXECUTED");',
      "});",
    ].join("\n"),
  });

  const runVitest = (args) =>
    process.platform === "win32"
      ? spawnSync(vitestBin, args, { cwd: stage, encoding: "utf8", timeout: 30_000 })
      : spawnSync(process.execPath, [vitestBin, ...args], { cwd: stage, encoding: "utf8", timeout: 30_000 });

  // 1. Short-cycle args: fast test passes, both heavy balance test files are skipped
  const shortArgs = vitestArgs(["shared/alpha"], { full: false, includeHeavy: false, root: stage });
  const shortRun = runVitest(shortArgs);
  assert.equal(shortRun.status, 0, `${shortRun.stdout}\n${shortRun.stderr}`);
  assert.match(shortRun.stdout, /1 passed/);
  assert.doesNotMatch(shortRun.stdout + shortRun.stderr, /HEAVY_BALANCE_EXECUTED|BALANCE_DIR_EXECUTED/);

  // 2. Negative control: without heavy exclusions, Vitest picks up and fails on the heavy balance tests
  const unfilteredArgs = vitestArgs(["shared/alpha"], { full: false, includeHeavy: true, root: stage });
  const unfilteredRun = runVitest(unfilteredArgs);
  assert.notEqual(unfilteredRun.status, 0, "expected unfiltered Vitest run to execute heavy balance tests");
  assert.match(unfilteredRun.stdout + unfilteredRun.stderr, /HEAVY_BALANCE_EXECUTED/);
  assert.match(unfilteredRun.stdout + unfilteredRun.stderr, /BALANCE_DIR_EXECUTED/);
});

test("the full cycle runs the installer's tests with the tool tests, only where the project has an installer", (t) => {
  const own = toolTestFiles(repoRoot);
  assert.ok(own.includes("stack/kit/bootstrap.test.mjs"), own.join(", "));
  assert.ok(own.includes("standard/cycle.test.mjs"));
  // The heavy 4-configuration matrix stays its own profile.
  assert.ok(!own.includes("standard/configurations.test.mjs"));

  // A project made from the canon has standard/ but no stack/kit: nothing missing is named.
  const other = mkdtempSync(join(tmpdir(), "p4-tools-"));
  t.after(() => rmSync(other, { recursive: true, force: true }));
  writeFiles(other, { "standard/a.test.mjs": "", "standard/configurations.test.mjs": "", "standard/b.mjs": "" });
  assert.deepEqual(toolTestFiles(other), ["standard/a.test.mjs"]);
});

test("the server binary the Rust tests start as their module-runner worker is built first, of the same slices", () => {
  // `cargo test` builds only test binaries: without this a test starts whatever stale
  // `target/debug/app-server` an earlier build of another tree or slice set left there.
  const build = ["build", "--locked", "-p", "app-server"];
  const short = buildCheckPlan(["shared/welcome"], { root: repoRoot });
  assert.deepEqual(short.workerBuildArgs, build);
  assert.equal(short.appSlice, "shared/welcome");
  assert.deepEqual(buildCheckPlan(["all"], { root: repoRoot }).workerBuildArgs, build);
  for (const mode of ["core", "quality", "packages", "canon", "configs"]) {
    assert.equal(buildCheckPlan([mode], { root: repoRoot }).workerBuildArgs, null, mode);
  }
  // check.mjs runs it before the Rust tests, in the same chain and with the same slices.
  const check = readFileSync(join(repoRoot, "standard/check.mjs"), "utf8");
  const built = check.indexOf('run("cargo", plan.workerBuildArgs, plan.appSlice');
  const tested = check.indexOf('run("cargo", plan.cargoArgs, plan.appSlice');
  assert.ok(built > 0 && tested > built, "the worker is built before cargo test");
  assert.match(check.slice(built, tested), /\.then\(\(\) =>\s*$/);
});
