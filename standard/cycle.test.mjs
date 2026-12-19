import { tmpdir } from "node:os";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  assertShortCycleExcludesHeavy,
  buildCheckPlan,
  isHeavyTestPath,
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
  const plan = buildCheckPlan(["workspace/welcome"], { root: repoRoot });
  assert.doesNotThrow(() => assertShortCycleExcludesHeavy(plan));
  assert.equal(plan.appSlice, "workspace/welcome");
  assert.ok(plan.vitestArgs.includes("src/slices/welcome/"));
  assert.ok(plan.cargoArgs.includes("-p"));
  assert.ok(plan.cargoArgs.includes("app-server"));

  assert.equal(isHeavyTestPath("workspace/features/alpha/sweep.balance.test.ts"), true);
  assert.equal(isHeavyTestPath("worlds/ship/features/flight/balance/montecarlo.test.ts"), true);
  assert.equal(isHeavyTestPath("workspace/features/alpha/stress.heavy.test.tsx"), true);
  assert.equal(isHeavyTestPath("workspace/features/alpha/view.test.tsx"), false);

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
    "workspace/features/alpha/view.test.tsx": [
      'import { expect, test } from "vitest";',
      'test("fast unit test runs in short cycle", () => {',
      "  expect(1 + 1).toBe(2);",
      "});",
    ].join("\n"),
    "workspace/features/alpha/sweep.balance.test.ts": [
      'import { test } from "vitest";',
      'test("heavy balance sweep MUST NOT run in short cycle", () => {',
      '  throw new Error("HEAVY_BALANCE_EXECUTED");',
      "});",
    ].join("\n"),
    "workspace/features/alpha/balance/montecarlo.test.ts": [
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
  const shortArgs = vitestArgs(["workspace/alpha"], { full: false, includeHeavy: false, root: stage });
  const shortRun = runVitest(shortArgs);
  assert.equal(shortRun.status, 0, `${shortRun.stdout}\n${shortRun.stderr}`);
  assert.match(shortRun.stdout, /1 passed/);
  assert.doesNotMatch(shortRun.stdout + shortRun.stderr, /HEAVY_BALANCE_EXECUTED|BALANCE_DIR_EXECUTED/);

  // 2. Negative control: without heavy exclusions, Vitest picks up and fails on the heavy balance tests
  const unfilteredArgs = vitestArgs(["workspace/alpha"], { full: false, includeHeavy: true, root: stage });
  const unfilteredRun = runVitest(unfilteredArgs);
  assert.notEqual(unfilteredRun.status, 0, "expected unfiltered Vitest run to execute heavy balance tests");
  assert.match(unfilteredRun.stdout + unfilteredRun.stderr, /HEAVY_BALANCE_EXECUTED/);
  assert.match(unfilteredRun.stdout + unfilteredRun.stderr, /BALANCE_DIR_EXECUTED/);
});
