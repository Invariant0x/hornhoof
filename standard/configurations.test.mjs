import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { directory, viewModule } from "./slices.mjs";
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

test("all four universal reference configurations build cleanly in isolation without optional directions or packages", () => {
  assert.deepEqual(
    REFERENCE_CONFIGURATIONS.map((c) => c.name),
    ["single-direction", "shared-only", "optional-modules", "minimal"],
  );

  const summary = verifyConfigurations({ root: repoRoot });
  assert.equal(summary.ok, true);
  assert.equal(summary.configurations.length, 4);

  for (const cfg of summary.configurations) {
    assert.ok(cfg.included.length >= 1, `${cfg.name} should include at least 1 slice`);
    assert.ok(cfg.excludedSlices.length >= 1, `${cfg.name} should verify excluded slices`);
    assert.ok(cfg.vite && cfg.vite.files >= 2, `${cfg.name} should emit Vite bundle files`);
    // The number of server-only slices changes with the project. Compare the actual Vite entries
    // with the real and generated files, independently of the flags used to select the imports.
    const inputs = REFERENCE_CONFIGURATIONS.find((c) => c.name === cfg.name).synthetic;
    const screens = cfg.included.flatMap((id) => {
      const file = `${viewModule(id, repoRoot)}.tsx`;
      const key = file.slice(directory(id, repoRoot).length + 1);
      const present = inputs[id] ? Object.hasOwn(inputs[id], key) : existsSync(join(repoRoot, file));
      return present ? [file] : [];
    });
    assert.deepEqual(cfg.vite.manifestViews, screens.sort(), cfg.name);
    assert.ok(cfg.rust.routesChecked, `${cfg.name} should verify routes.rs`);
    assert.ok(cfg.rust.testsPassed >= 1, `${cfg.name} should pass Rust catalog & slice tests`);
  }

  // Configurations without the 3D ship direction must exclude Three.js/3D assets and stay smaller than single-direction
  const byName = Object.fromEntries(summary.configurations.map((c) => [c.name, c]));
  const optional = byName["optional-modules"];
  assert.ok(optional.included.includes("shared/background-check"));
  assert.ok(optional.vite.manifestViews.every((v) => !v.includes("/background-check/")));
  assert.ok(
    byName["shared-only"].vite.totalBytes < byName["single-direction"].vite.totalBytes,
    "shared-only bundle should exclude direction/3D assets and be smaller than single-direction",
  );
  assert.ok(
    byName["optional-modules"].vite.totalBytes < byName["single-direction"].vite.totalBytes,
    "optional-modules bundle should exclude ship/3D assets and be smaller than single-direction",
  );
  assert.ok(
    byName["minimal"].vite.totalBytes < byName["shared-only"].vite.totalBytes,
    "minimal bundle should exclude optional workspace modules and be smaller than shared-only",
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
  assert.equal(result.rust.appSlice, "directions/minimal/surface");
  assert.ok(result.rust.testsPassed >= 5);
});

test("an unreadable feature.json of an excluded slice stops only a build without APP_SLICE", () => {
  // The positive half runs in the APP_SLICE control above (it holds an unreadable passport too).
  assert.equal(verifyBrokenPassportStopsFullBuild({ root: repoRoot }), true);
});

test("negative controls: routes.rs and Vite bundle isolation checks reject leaked excluded slices and packages", () => {
  const validRoutes = [
    'mod directions_in_minimal_in_surface { pub(super) fn routes() {} }',
    'fn registry() { vec![("directions/minimal/surface", "Minimal Surface", directions_in_minimal_in_surface::routes())] }',
  ].join("\n");
  assert.doesNotThrow(() =>
    assertRoutesIsolation(validRoutes, ["directions/minimal/surface"], ["directions/ship/flight", "shared/optional-module"]),
  );

  // Leaked excluded slice in routes.rs
  const leakedRoutes = validRoutes + '\nmod directions_in_ship_in_flight {}\n';
  assert.throws(
    () => assertRoutesIsolation(leakedRoutes, ["directions/minimal/surface"], ["directions/ship/flight"]),
    /исключённый срез directions\/ship\/flight/,
  );

  // Missing included slice in routes.rs
  assert.throws(
    () => assertRoutesIsolation("fn registry() { vec![] }", ["directions/minimal/surface"], []),
    /отсутствует включённый срез directions\/minimal\/surface/,
  );

  // Valid Vite manifest & bundle
  const validManifest = {
    "src/slices/directions/minimal/surface/ui/web/view.tsx": { file: "assets/surface.js" },
  };
  const validFiles = [
    { rel: "assets/surface.js", content: 'export const m = "MINIMAL_SURFACE_DIRECTION_MARKER";', bytes: 50 },
  ];
  assert.doesNotThrow(() =>
    assertBundleIsolation(
      validManifest,
      validFiles,
      ["directions/minimal/surface"],
      ["directions/ship/flight", "shared/optional-module"],
      ["WebGLRenderer", "xterm"],
      ["MINIMAL_SURFACE_DIRECTION_MARKER"],
    ),
  );

  // Leaked Three.js WebGLRenderer marker in bundle
  const leakedThree = [
    ...validFiles,
    { rel: "assets/vendor.js", content: "class WebGLRenderer {}", bytes: 24 },
  ];
  assert.throws(
    () => assertBundleIsolation(validManifest, leakedThree, ["directions/minimal/surface"], [], ["WebGLRenderer"]),
    /WebGLRenderer/,
  );

  // Leaked excluded slice in Vite manifest
  const leakedManifest = {
    ...validManifest,
    "src/slices/shared/optional-module/ui/web/view.tsx": { file: "assets/optional.js" },
  };
  assert.throws(
    () => assertBundleIsolation(leakedManifest, validFiles, ["directions/minimal/surface"], ["shared/optional-module"], []),
    /исключённый срез shared\/optional-module/,
  );

  // Missing required marker for included slice
  assert.throws(
    () => assertBundleIsolation(validManifest, validFiles, ["directions/minimal/surface"], [], [], ["MISSING_SLICE_MARKER"]),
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

test("the manifest must contain declared views and omit API-only slices", (t) => {
  const root = mkdtempSync(join(tmpdir(), "cfg-view-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFileSync(join(root, "project.json"), readFileSync(join(repoRoot, "project.json")));
  const id = "shared/mail";
  const dir = join(root, "src/slices", id);
  mkdirSync(join(dir, "ui/web"), { recursive: true });
  const manifest = { [`src/slices/${id}/ui/web/view.tsx`]: {} };
  const check = (bundle) => assertBundleIsolation(bundle, [], [id], [], [], [], root);
  const declare = (screen) => writeFileSync(join(dir, "feature.json"), JSON.stringify({ id, screen }));
  declare(false);
  assert.doesNotThrow(() => check({}));
  assert.throws(() => check(manifest), /экран серверного/);
  declare(true);
  assert.throws(() => check({}), /отсутствует view/);
  assert.doesNotThrow(() => check(manifest));
  declare(undefined);
  assert.doesNotThrow(() => check({}));
  writeFileSync(join(dir, "ui/web/view.tsx"), "export const title = 'mail';");
  assert.throws(() => check({}), /отсутствует view/);
});
