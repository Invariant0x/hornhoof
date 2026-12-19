import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  assertBundleIsolation,
  assertRoutesIsolation,
  REFERENCE_CONFIGURATIONS,
  verifyAfterRemovingOptionalSlices,
  verifyAppSliceIgnoresBrokenExcludedSlice,
  verifyBrokenPassportStopsFullBuild,
  verifyConfigurations,
} from "./configurations.mjs";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));

test("all four universal reference configurations build cleanly in isolation without optional worlds or packages", () => {
  assert.deepEqual(
    REFERENCE_CONFIGURATIONS.map((c) => c.name),
    ["single-world", "no-world", "optional-modules", "minimal"],
  );

  const summary = verifyConfigurations({ root: repoRoot });
  assert.equal(summary.ok, true);
  assert.equal(summary.configurations.length, 4);

  for (const cfg of summary.configurations) {
    assert.ok(cfg.included.length >= 1, `${cfg.name} should include at least 1 slice`);
    assert.ok(cfg.excludedSlices.length >= 1, `${cfg.name} should verify excluded slices`);
    assert.ok(cfg.vite && cfg.vite.files >= 2, `${cfg.name} should emit Vite bundle files`);
    assert.ok(cfg.rust.routesChecked, `${cfg.name} should verify routes.rs`);
    assert.ok(cfg.rust.testsPassed >= 1, `${cfg.name} should pass Rust catalog & slice tests`);
  }

  // Configurations without the 3D ship world must exclude Three.js/3D assets and stay smaller than single-world
  const byName = Object.fromEntries(summary.configurations.map((c) => [c.name, c]));
  assert.ok(
    byName["no-world"].vite.totalBytes < byName["single-world"].vite.totalBytes,
    "no-world bundle should exclude world/3D assets and be smaller than single-world",
  );
  assert.ok(
    byName["optional-modules"].vite.totalBytes < byName["single-world"].vite.totalBytes,
    "optional-modules bundle should exclude ship/3D assets and be smaller than single-world",
  );
  assert.ok(
    byName["minimal"].vite.totalBytes < byName["no-world"].vite.totalBytes,
    "minimal bundle should exclude optional workspace modules and be smaller than no-world",
  );
});

test("builds and package audits pass after deleting optional/deprecated slices without false positives", () => {
  const pruned = verifyAfterRemovingOptionalSlices({ root: repoRoot });
  assert.ok(pruned.removedSlices.length >= 1, "expected at least one optional slice to be removed");
  assert.equal(pruned.packageAuditPassed, true);
  assert.equal(pruned.staleImportRejected, true);
  assert.equal(pruned.rust.routesChecked, true);
  assert.ok(pruned.rust.testsPassed >= 1);
  assert.ok(pruned.vite && pruned.vite.files >= 2);
});

test("negative control: APP_SLICE compiles cleanly even when an excluded slice on disk has broken Rust syntax", () => {
  const result = verifyAppSliceIgnoresBrokenExcludedSlice({ root: repoRoot });
  assert.equal(result.name, "minimal");
  assert.equal(result.rust.appSlice, "worlds/minimal/surface");
  assert.ok(result.rust.testsPassed >= 2);
});

test("an unreadable feature.json of an excluded slice stops only a build without APP_SLICE", () => {
  // The positive half runs in the APP_SLICE control above (it holds an unreadable passport too).
  assert.equal(verifyBrokenPassportStopsFullBuild({ root: repoRoot }), true);
});

test("negative controls: routes.rs and Vite bundle isolation checks reject leaked excluded slices and packages", () => {
  const validRoutes = [
    'mod worlds_in_minimal_in_surface { pub(super) fn routes() {} }',
    'fn registry() { vec![("worlds/minimal/surface", "Minimal Surface", worlds_in_minimal_in_surface::routes())] }',
  ].join("\n");
  assert.doesNotThrow(() =>
    assertRoutesIsolation(validRoutes, ["worlds/minimal/surface"], ["worlds/ship/flight", "workspace/optional-module"]),
  );

  // Leaked excluded slice in routes.rs
  const leakedRoutes = validRoutes + '\nmod worlds_in_ship_in_flight {}\n';
  assert.throws(
    () => assertRoutesIsolation(leakedRoutes, ["worlds/minimal/surface"], ["worlds/ship/flight"]),
    /исключённый срез worlds\/ship\/flight/,
  );

  // Missing included slice in routes.rs
  assert.throws(
    () => assertRoutesIsolation("fn registry() { vec![] }", ["worlds/minimal/surface"], []),
    /отсутствует включённый срез worlds\/minimal\/surface/,
  );

  // Valid Vite manifest & bundle
  const validManifest = {
    "src/slices/surface/ui/web/view.tsx": { file: "assets/surface.js" },
  };
  const validFiles = [
    { rel: "assets/surface.js", content: 'export const m = "MINIMAL_SURFACE_WORLD_MARKER";', bytes: 50 },
  ];
  assert.doesNotThrow(() =>
    assertBundleIsolation(
      validManifest,
      validFiles,
      ["worlds/minimal/surface"],
      ["worlds/ship/flight", "workspace/optional-module"],
      ["WebGLRenderer", "xterm"],
      ["MINIMAL_SURFACE_WORLD_MARKER"],
    ),
  );

  // Leaked Three.js WebGLRenderer marker in bundle
  const leakedThree = [
    ...validFiles,
    { rel: "assets/vendor.js", content: "class WebGLRenderer {}", bytes: 24 },
  ];
  assert.throws(
    () => assertBundleIsolation(validManifest, leakedThree, ["worlds/minimal/surface"], [], ["WebGLRenderer"]),
    /WebGLRenderer/,
  );

  // Leaked excluded slice in Vite manifest
  const leakedManifest = {
    ...validManifest,
    "src/slices/optional-module/ui/web/view.tsx": { file: "assets/optional.js" },
  };
  assert.throws(
    () => assertBundleIsolation(leakedManifest, validFiles, ["worlds/minimal/surface"], ["workspace/optional-module"], []),
    /исключённый срез workspace\/optional-module/,
  );

  // Missing required marker for included slice
  assert.throws(
    () => assertBundleIsolation(validManifest, validFiles, ["worlds/minimal/surface"], [], [], ["MISSING_SLICE_MARKER"]),
    /отсутствует обязательный маркер.*MISSING_SLICE_MARKER/,
  );
});

test("a failing cargo step names the compiler errors and keeps its stage: error[E…] in the message, not the tail of a JSON stream", async (t) => {
  const { runSync, dropStage } = await import("./configurations.mjs");
  const dir = mkdtempSync(join(tmpdir(), "cfg-fail-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const message = (level, code, text) => JSON.stringify({ reason: "compiler-message", message: { level, code: { code }, message: text, rendered: `${level}[${code}]: ${text}\n --> src/x.rs:1:1\n` } });
  const lines = [
    message("warning", "W0001", "unused variable"),
    ...Array.from({ length: 12 }, (_, i) => message("error", `E04${25 + i}`, `cannot find value n${i}`)),
    JSON.stringify({ reason: "build-finished", success: false }),
    ...Array.from({ length: 400 }, (_, i) => JSON.stringify({ reason: "compiler-artifact", target: { name: `pad-${i}`, src_path: "/x".repeat(40) } })),
  ].join("\n");
  writeFileSync(join(dir, "step.mjs"), `console.log(${JSON.stringify(lines)}); process.exit(101);\n`);
  let failure;
  try { runSync(process.execPath, ["step.mjs"], { cwd: dir, env: process.env }); } catch (error) { failure = error; }
  assert.ok(failure, "the failing step throws");
  assert.match(failure.message, /error\[E0425\]: cannot find value n0/);
  assert.doesNotMatch(failure.message, /unused variable/, "warnings are not errors");
  assert.doesNotMatch(failure.message, /"reason":"compiler-artifact"/, "no tail of the JSON stream");
  assert.match(failure.message, /ещё 2 ошибок/, "the first ten are shown and the rest counted");
  const path = /полный вывод: (\S+)/.exec(failure.message)?.[1];
  assert.ok(path && existsSync(path), "the path of the full output is named and the file exists");
  assert.match(readFileSync(path, "utf8"), /compiler-artifact/);
  dropStage(dir); // a stage of a failure stays for the reader
  assert.ok(existsSync(dir), "the stage of a failed step is not removed");
});

// A probe that expects its cargo step to fail must not leave the stage of that failure behind (67 MB each run; the stage of an unexpected failure stays).
test("an expected failure of the broken-passport probe leaves no stage behind", () => {
  const targetDir = join(repoRoot, "target");
  mkdirSync(targetDir, { recursive: true });
  const stages = () => readdirSync(targetDir).filter((name) => name.startsWith("p4-cfg-")).sort();
  const before = stages();
  assert.equal(verifyBrokenPassportStopsFullBuild({ root: repoRoot }), true);
  assert.deepEqual(stages(), before);
});
