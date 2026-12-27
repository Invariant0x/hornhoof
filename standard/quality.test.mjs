import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  analyzeRustFunctions,
  analyzeTsFunctions,
  auditQuality,
  crossOwnerCopies,
  formatQualityReport,
  isGeneratedSource,
} from "./quality.mjs";
import { canonical, translate } from "./fixture-paths.mjs";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
const qualityCli = fileURLToPath(new URL("./quality.mjs", import.meta.url));

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(translate(files))) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function initGitRepo(t, baseFiles) {
  const root = mkdtempSync(join(tmpdir(), "quality-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  symlinkSync(join(repoRoot, "node_modules"), join(root, "node_modules"));
  writeFiles(root, {
    "project.json": JSON.stringify({ project_id: "p-fixture-1a2b3c", title: "Fixture", owner: "captain", kind: "web-server", targets: ["web", "server"] }),
    "package.json": JSON.stringify({
      name: "quality-fixture",
      type: "module",
      scripts: { lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0" },
      devDependencies: { oxlint: "^1.0.0", vitest: "^4.0.0" },
      imports: { "#controls": "./shared/ui/controls.tsx" },
    }),
    "tsconfig.json": JSON.stringify({
      compilerOptions: { paths: { "@contract": ["./shared/contract.ts"] } },
    }),
    "core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\n',
    "core/src/lib.rs": "pub fn ready() -> bool {\n    true\n}\n",
    "shared/contract.ts": "export type Feature = { id: string };\n",
    "shared/ui/controls.tsx": 'import { useState } from "react";\nexport const C = () => useState(0);\n',
    "shared/features/alpha/feature.json": JSON.stringify({ title: "Alpha", acceptance: ["ok"] }),
    "shared/features/alpha/api.rs": "pub fn alpha_ok() -> bool {\n    true\n}\n",
    "shared/features/alpha/view.tsx": 'import type { Feature } from "@contract";\nimport { C } from "#controls";\nexport default function Alpha(_p: Feature) {\n  void C;\n  return null;\n}\n',
    "shared/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    ...baseFiles,
  });

  const git = (...args) =>
    execFileSync("git", args, {
      cwd: root,
      encoding: "utf8",
      env: {
        ...process.env,
        GIT_AUTHOR_NAME: "Test",
        GIT_AUTHOR_EMAIL: "test@local",
        GIT_COMMITTER_NAME: "Test",
        GIT_COMMITTER_EMAIL: "test@local",
      },
    });
  git("init", "-q");
  git("add", ".");
  git("commit", "-q", "-m", "base");
  const baseSha = git("rev-parse", "HEAD").trim();
  return { root, baseSha, git };
}

test("TS and Rust parsers measure function size, complexity and nesting accurately", () => {
  const tsCode = [
    "export function complex(a: number, b: number, c: boolean) {",
    "  if (a > 0 && b > 0) {",
    "    for (let i = 0; i < a; i++) {",
    "      if (c || i % 2 === 0) {",
    "        while (b > 0) {",
    "          if (b === 1) break;",
    "          b--;",
    "        }",
    "      }",
    "    }",
    "  }",
    "  return a > b ? a : b;",
    "}",
  ].join("\n");
  const tsFns = analyzeTsFunctions("sample.ts", tsCode);
  assert.equal(tsFns.length, 1);
  assert.equal(tsFns[0].name, "complex");
  assert.equal(tsFns[0].lines, 13);
  assert.ok(tsFns[0].complexity >= 8, `expected complexity >= 8, got ${tsFns[0].complexity}`);
  assert.equal(tsFns[0].maxNesting, 5);

  const rustCode = [
    "trait Ignored { fn decl_only(&self) -> usize; }",
    "pub fn rust_complex(items: &[i32], flag: bool) -> i32 {",
    "    // if while for loop match inside comment must not count",
    '    let _s = "if while for && || inside string";',
    "    let mut total = 0;",
    "    for &x in items {",
    "        if x > 0 && flag {",
    "            match x {",
    "                1 => total += 1,",
    "                2 => total += 2,",
    "                _ => total += x,",
    "            }",
    "        }",
    "    }",
    "    total",
    "}",
  ].join("\n");
  const rsFns = analyzeRustFunctions(rustCode);
  assert.equal(rsFns.length, 1);
  assert.equal(rsFns[0].name, "rust_complex");
  assert.equal(rsFns[0].lines, 15);
  assert.ok(rsFns[0].complexity >= 6, `expected rust complexity >= 6, got ${rsFns[0].complexity}`);
  assert.equal(rsFns[0].maxNesting, 3);
});

test("generated code and vendor artifacts are excluded without false positives", () => {
  assert.equal(isGeneratedSource("dist/assets/index.js"), true);
  assert.equal(isGeneratedSource("target/debug/out.rs"), true);
  assert.equal(isGeneratedSource("shared/types.d.ts"), true);
  assert.equal(isGeneratedSource("shared/bundle.min.js"), true);
  assert.equal(isGeneratedSource("package-lock.json"), true);
  assert.equal(isGeneratedSource("shared/gen.ts", "// @generated by tool — DO NOT EDIT\nexport const x = 1;\n"), true);
  assert.equal(isGeneratedSource(canonical("shared/features/alpha/view.tsx"), "export default function V() { return null; }\n"), false);
  // Ordinary words about something generated switch no check of the file off.
  assert.equal(isGeneratedSource("shared/gen.ts", "// The title generated by the model is cut here: do not edit it by hand.\nexport const x = 1;\n"), false);
});

test("diagnostic thresholds report new vs pre-existing issues without blocking solely for line count", (t) => {
  const preExistingLong = [
    "export function legacy() {",
    "  let sum = 0;",
    ...Array.from({ length: 25 }, (_, i) => `  sum += ${i};`),
    "  return sum;",
    "}",
    "",
  ].join("\n");

  const { root, baseSha } = initGitRepo(t, {
    "shared/features/alpha/legacy.ts": preExistingLong,
  });

  // Add a new long function in an integration file and touch legacy.ts without making legacy() worse
  writeFiles(root, {
    "shared/features/alpha/legacy.ts": preExistingLong + "\nexport const marker = 1;\n",
    "src/app/server/src/integration.rs": [
      "pub fn new_integration_fn(n: i32) -> i32 {",
      "    let mut acc = 0;",
      ...Array.from({ length: 26 }, (_, i) => `    acc += n + ${i};`),
      "    acc",
      "}",
      "",
    ].join("\n"),
    "shared/features/alpha/gen.ts": [
      "// @generated — DO NOT EDIT",
      ...Array.from({ length: 50 }, (_, i) => `export const g${i} = ${i};`),
      "",
    ].join("\n"),
  });

  const report = auditQuality({
    root,
    base: baseSha,
    runLint: true,
    runFmt: false,
    thresholds: { fileLines: 20, functionLines: 20, functionComplexity: 15, functionNesting: 4 },
  });

  // Crucial: purely diagnostic size thresholds NEVER fail the build (ok === true)
  assert.equal(report.ok, true, JSON.stringify(report.errors));
  assert.ok(report.skippedGenerated.includes(canonical("shared/features/alpha/gen.ts")));
  assert.ok(report.integrationFiles.includes("src/app/server/src/integration.rs"));

  const newFnDiag = report.diagnostics.find(
    (d) => d.kind === "function-size" && d.file === "src/app/server/src/integration.rs",
  );
  assert.ok(newFnDiag, "expected new function-size diagnostic in integration file");
  assert.equal(newFnDiag.status, "new");

  const legacyFnDiag = report.diagnostics.find(
    (d) => d.kind === "function-size" && d.file === canonical("shared/features/alpha/legacy.ts"),
  );
  assert.ok(legacyFnDiag, "expected pre-existing function-size diagnostic in legacy.ts");
  assert.equal(legacyFnDiag.status, "pre-existing");

  const text = formatQualityReport(report);
  assert.match(text, /errors \(blocking\): 0/);
  assert.match(text, /src\/app\/server\/src\/integration\.rs/);
});

test("detects local and cross-file substantial duplicates (including renamed identifiers) without false positives on small blocks", (t) => {
  const substantialBlockA = [
    "export function computeReportA(items: number[], scale: number, bias: number) {",
    "  let sum = 0;",
    "  let peak = 0;",
    "  let count = 0;",
    "  for (const item of items) {",
    "    if (item > 0) {",
    "      const adjusted = item * scale + bias;",
    "      sum += adjusted;",
    "      if (adjusted > peak) peak = adjusted;",
    "      count += 1;",
    "    }",
    "  }",
    "  const avg = count > 0 ? sum / count : 0;",
    "  return { sum, peak, avg, count };",
    "}",
    "",
  ].join("\n");

  const substantialBlockRenamed = [
    "export function summarizeBatchB(values: number[], factor: number, offset: number) {",
    "  let total = 0;",
    "  let high = 0;",
    "  let seen = 0;",
    "  for (const val of values) {",
    "    if (val > 0) {",
    "      const next = val * factor + offset;",
    "      total += next;",
    "      if (next > high) high = next;",
    "      seen += 1;",
    "    }",
    "  }",
    "  const mean = seen > 0 ? total / seen : 0;",
    "  return { total, high, mean, seen };",
    "}",
    "",
  ].join("\n");

  const { root, baseSha } = initGitRepo(t, {
    "shared/features/beta/feature.json": JSON.stringify({ title: "Beta", acceptance: ["ok"] }),
    "shared/features/beta/api.rs": "pub fn beta_ok() -> bool {\n    true\n}\n",
    "shared/features/beta/view.tsx": 'import type { Feature } from "@contract";\nexport default function Beta(_p: Feature) { return null; }\n',
    "shared/features/beta/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    "shared/features/beta/calc.ts": substantialBlockA,
  });

  // 1. Cross-file duplicate + local duplicate in shared/features/alpha/dup.ts
  writeFiles(root, {
    "shared/features/alpha/dup.ts": substantialBlockRenamed + "\n" + substantialBlockRenamed.replace("summarizeBatchB", "summarizeBatchC"),
    // Small 3-line helper must NOT trigger duplication
    "shared/features/alpha/small.ts": "export function tinyA(x: number) {\n  return x + 1;\n}\nexport function tinyB(y: number) {\n  return y + 1;\n}\n",
    // Pure string/data tables must NOT trigger false-positive cross-file duplication
    "shared/features/alpha/tableA.ts": "export const labelsA = [\n" + Array.from({ length: 14 }, (_, i) => `  ["k${i}", "en${i}", "ru${i}"],`).join("\n") + "\n];\n",
    "shared/features/alpha/tableB.ts": "export const labelsB = [\n" + Array.from({ length: 14 }, (_, i) => `  ["m${i}", "pt${i}", "de${i}"],`).join("\n") + "\n];\n",
  });

  const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false });
  assert.equal(report.ok, false);
  assert.ok(report.errors.some((e) => e.kind === "duplicate-cross"));
  assert.ok(
    report.diagnostics.some((d) => d.kind === "duplicate-cross" && d.file === canonical("shared/features/alpha/dup.ts") && d.otherFile === canonical("shared/features/beta/calc.ts")),
    `expected cross-file duplicate, got: ${JSON.stringify(report.diagnostics)}`,
  );
  assert.ok(
    report.diagnostics.some((d) => d.kind === "duplicate-local" && d.file === canonical("shared/features/alpha/dup.ts")),
    `expected local duplicate, got: ${JSON.stringify(report.diagnostics)}`,
  );
  assert.ok(
    !report.diagnostics.some((d) => d.file === canonical("shared/features/alpha/small.ts")),
    "small helper should not produce duplicate false positive",
  );
  assert.ok(
    !report.diagnostics.some((d) => d.file === canonical("shared/features/alpha/tableA.ts") || d.file === canonical("shared/features/alpha/tableB.ts")),
    "pure string/data tables should not produce duplicate false positives",
  );
});

test("negative controls: architectural VSA violations, lint errors and rustfmt violations block quality gate", (t) => {
  // 1. VSA cross-slice import violation MUST block
  {
    const { root, baseSha } = initGitRepo(t, {
      "shared/features/beta/feature.json": JSON.stringify({ title: "Beta", acceptance: ["ok"] }),
      "shared/features/beta/api.rs": "pub fn ok() -> bool {\n    true\n}\n",
      "shared/features/beta/secret.ts": "export const secret = 1;\n",
      "shared/features/beta/view.tsx": 'import type { Feature } from "@contract";\nexport default function B(_p: Feature) { return null; }\n',
      "shared/features/beta/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    });
    writeFiles(root, {
      "shared/features/alpha/leak.ts": 'import { secret } from "../beta/secret";\nexport { secret };\n',
    });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false });
    assert.equal(report.ok, false);
    assert.ok(report.errors.some((e) => e.kind === "vsa-boundary"));
  }

  // 2. Real oxlint error MUST block (using existing oxlint, not duplicating linter rules)
  {
    const { root, baseSha } = initGitRepo(t);
    writeFiles(root, {
      "shared/features/alpha/badlint.ts": "export function bad() {\n  const unusedVar = 42;\n  return 1;\n}\n",
    });
    const report = auditQuality({ root, base: baseSha, runLint: true, runFmt: false });
    assert.equal(report.ok, false);
    assert.ok(report.errors.some((e) => e.kind === "lint"));
  }

  // 3. Real rustfmt formatting violation MUST block
  {
    const { root, baseSha } = initGitRepo(t);
    writeFiles(root, {
      "shared/features/alpha/api.rs": "pub fn alpha_ok()->bool{   true   }\n",
    });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: true });
    if (report.checks.format.ran) {
      assert.equal(report.ok, false);
      assert.ok(report.errors.some((e) => e.kind === "format"));
    }
  }

  // 3b. Each changed file is judged alone: an unchanged unformatted file reached through #[path] does not block,
  //     a changed file must be formatted even if its base version was not
  {
    const { root, baseSha } = initGitRepo(t, {
      "shared/features/alpha/old.rs": "pub fn old_ok()->bool{   true   }\n",
      "shared/features/alpha/clean.rs": "#[path = \"child.rs\"]\nmod child;\n\npub fn clean_ok() -> bool {\n    true\n}\n",
      "shared/features/alpha/child.rs": "pub fn child_ok()->bool{   true   }\n",
    });
    writeFiles(root, {
      "shared/features/alpha/old.rs": "pub fn old_ok()->bool{   true   }\npub fn old_two()->bool{ false }\n",
      "shared/features/alpha/clean.rs": "#[path = \"child.rs\"]\nmod child;\n\npub fn clean_ok() -> bool {\n    false\n}\n",
    });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: true });
    if (report.checks.format.ran) {
      const format = report.errors.filter((e) => e.kind === "format").map((e) => e.message).join("\n");
      assert.match(format, /old\.rs/);
      assert.doesNotMatch(format, /clean\.rs|child\.rs/);
    }
  }

  // 4. Diff-based VSA audit rules (C1 global CSS, A3 cross-slice URL, B1 host slice-internal import, F1 feature.json schema, D3 dead_code advisory)
  {
    const { root, baseSha } = initGitRepo(t, {
      "shared/features/beta/feature.json": JSON.stringify({ title: "Beta", acceptance: ["ok"] }),
      "shared/features/beta/api.rs": "pub fn ok() -> bool {\n    true\n}\n",
      "shared/features/beta/internal.ts": "export const internal = 1;\n",
      "shared/features/beta/view.tsx": 'import type { Feature } from "@contract";\nexport default function B(_p: Feature) { return null; }\n',
      "shared/features/beta/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
      "src/app/web/host.ts": 'import B from "../../../shared/features/beta/view";\nexport { B };\n',
    });
    writeFiles(root, {
      "shared/features/alpha/global.css": "body { color: red; }\n",
      "shared/features/alpha/view.module.css": ":global(body) { margin: 0; }\n",
      "shared/features/alpha/urlLeak.ts": 'export const u = "/api/shared/beta/state";\n',
      "shared/features/alpha/feature.json": JSON.stringify({ title: "Alpha", acceptance: ["ok"], extra: true }),
      "src/app/web/host.ts": [
        'import B from "../../../shared/features/beta/view";',
        'import { internal } from "../../../shared/features/beta/internal";',
        'import G from "../../slices/shared/gamma/ui/web/index";',
        'import { secret } from "../../slices/shared/gamma/logic/secret";',
        "export { B, G, internal, secret };",
      ].join("\n"),
      "shared/features/alpha/api.rs": "#[allow(dead_code)]\nfn unused_helper() {}\npub fn alpha_ok() -> bool {\n    true\n}\n",
    });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false });
    assert.equal(report.ok, false);
    const errorKinds = new Set(report.errors.map((e) => e.kind));
    assert.ok(errorKinds.has("vsa-css-global"), `missing vsa-css-global: ${JSON.stringify(report.errors)}`);
    assert.ok(errorKinds.has("vsa-cross-slice-url"), `missing vsa-cross-slice-url: ${JSON.stringify(report.errors)}`);
    assert.ok(errorKinds.has("vsa-host-slice-internal"), `missing vsa-host-slice-internal: ${JSON.stringify(report.errors)}`);
    const hostErrors = report.errors.filter((e) => e.kind === "vsa-host-slice-internal").map((e) => e.message).join("\n");
    assert.match(hostErrors, /gamma\/logic\/secret/);
    assert.doesNotMatch(hostErrors, /gamma\/ui\/web\/index/);
    assert.ok(errorKinds.has("vsa-feature-schema"), `missing vsa-feature-schema: ${JSON.stringify(report.errors)}`);
    assert.ok(
      report.diagnostics.some((d) => d.kind === "dead-code-allow" && d.status === "new"),
      `missing dead-code-allow diagnostic: ${JSON.stringify(report.diagnostics)}`,
    );
  }
});

test("the host reaches a slice's insides by no route: re-export, dynamic import, require (Neon M01 BLOCKER-5: P6)", (t) => {
  const routes = {
    "export *": 'export * from "../../slices/shared/gamma/ui/web/Internal";\n',
    "export { x } from": 'export { inner } from "../../slices/shared/gamma/ui/web/Internal";\n',
    "dynamic import": 'export const x = () => import("../../slices/shared/gamma/ui/web/Internal");\n',
    "require": 'export const x = require("../../slices/shared/gamma/logic/secret");\n',
  };
  for (const [name, code] of Object.entries(routes)) {
    const { root, baseSha } = initGitRepo(t, { "src/app/web/app.tsx": "export const app = 1;\n" });
    writeFiles(root, { "src/app/web/app.tsx": code });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false });
    const host = report.errors.filter((e) => e.kind === "vsa-host-slice-internal");
    assert.equal(host.length, 1, `expected the host route to block: ${name}: ${JSON.stringify(report.errors)}`);
  }
  // Positive: the public entry by every route, and type-only re-exports of the insides, pass.
  const { root, baseSha } = initGitRepo(t, { "src/app/web/app.tsx": "export const app = 1;\n" });
  writeFiles(root, {
    "src/app/web/app.tsx": [
      'export * from "../../slices/shared/gamma/ui/web/index";',
      'export const lazy = () => import("../../slices/shared/gamma/ui/web/view");',
      'export type { Inner } from "../../slices/shared/gamma/ui/web/Internal";',
      "",
    ].join("\n"),
  });
  const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false });
  assert.deepEqual(report.errors.filter((e) => e.kind === "vsa-host-slice-internal"), []);
});

test("CLI quality.mjs runs cleanly against current repository changes from base without blocking errors", () => {
  const res = spawnSync(process.execPath, [qualityCli, "HEAD", "--json"], {
    cwd: repoRoot,
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(res.status, 0, `${res.stdout}\n${res.stderr}`);
  const parsed = JSON.parse(res.stdout);
  assert.equal(parsed.ok, true);
  assert.ok(Array.isArray(parsed.files));
  assert.ok(Array.isArray(parsed.diagnostics));
});

test("owner boundaries hold even when both files changed and the first already had the body", (t) => {
  const block = [
    "export function count(input: number[]) {",
    "  let sum = 0;",
    "  let high = 0;",
    "  for (const item of input) {",
    "    if (item > 0) {",
    "      sum += item;",
    "      if (item > high) {",
    "        high = item;",
    "      }",
    "    }",
    "  }",
    "  return [sum, high];",
    "}", "",
  ].join("\n");
  const alpha = "shared/features/alpha/fold.ts", beta = "shared/features/beta/fold.ts";
  const { root, baseSha } = initGitRepo(t, { [alpha]: block });
  writeFiles(root, { [alpha]: block + "// unrelated change\n", [beta]: block });
  const run = () => auditQuality({ root, base: baseSha, runLint: false, runFmt: false, runBoundaries: false });
  const report = run();
  assert.ok(report.errors.some((e) => e.kind === "duplicate-cross"), JSON.stringify(report.errors));
  assert.equal(report.ok, false);
  writeFiles(root, { [beta]: "export const count = 0;\n" });
  assert.equal(run().ok, true);
});

test("a web slice may declare its screen and still cannot smuggle in other keys", (t) => {
  const { root, baseSha } = initGitRepo(t, {});
  const save = (extra) => {
    writeFiles(root, { "shared/features/alpha/feature.json": JSON.stringify({ title: "Mail", acceptance: ["new"], screen: true, ...extra }) });
    return auditQuality({ root, base: baseSha, runLint: false, runFmt: false }).errors.map((e) => e.kind);
  };
  assert.deepEqual(save({}), []);
  assert.ok(save({ bypass: true }).includes("vsa-feature-schema"));
});

test("data declarations and Rust test bodies have no second runtime owner, a duplicated function does", (t) => {
  const { root, baseSha } = initGitRepo(t, {});
  const code = [
    "fn compute(numbers: &[usize]) -> usize {",
    "    let mut total = 0;",
    "    let mut high = 0;",
    "    for item in numbers {",
    "        if *item > 0 {",
    "            total += *item;",
    "            if *item > high {",
    "                high = *item;",
    "            }",
    "        }",
    "    }",
    "    total + high",
    "}",
  ].join("\n");
  const values = Array.from({ length: 18 }, (_, i) => "const N" + i + ": usize = " + i + ";").join("\n");
  const compare = (body) => {
    writeFiles(root, { "shared/features/alpha/report.rs": body, "shared/features/beta/report.rs": body });
    const report = auditQuality({ root, base: baseSha, runLint: false, runFmt: false, runBoundaries: false });
    return report.errors.filter((e) => e.kind === "duplicate-cross");
  };
  assert.deepEqual(compare(values), []);
  assert.deepEqual(compare(values + "\n#[cfg(test)] mod checks {\n" + code + "\n}"), []);
  assert.ok(compare(code).length > 0);
});

test("A3 keeps unrelated signatures and JSX callbacks separate, and detects renamed code in a handler", (t) => {
  const { root } = initGitRepo(t, {});
  const alpha = "shared/features/alpha/form.tsx", beta = "directions/desk/features/beta/form.tsx";
  const short = Array.from({ length: 11 }, (_, i) => "function item" + i + "(x: number) {\n  return x + 1;\n}").join("\n");
  const props = Array.from({ length: 11 }, (_, i) => "  onItem" + i + "={() => set(" + i + ")}").join("\n");
  const distinct = short + "\nexport const view = <Form\n" + props + "\n/>;\n";
  writeFiles(root, { [alpha]: distinct, [beta]: distinct });
  assert.deepEqual(crossOwnerCopies(root), []);
  const handler = [
    "export const trigger = <Action onClick={() => {",
    "  let sum = 0;",
    "  let count = 0;",
    "  for (const value of items) {",
    "    if (value > 0) {",
    "      count += 1;",
    "      if (count > 1) {",
    "        sum += value;",
    "      }",
    "    }",
    "  }",
    "  set(sum);",
    "}} />;",
  ].join("\n");
  writeFiles(root, { [alpha]: handler, [beta]: handler.replaceAll("count", "n") });
  assert.match(crossOwnerCopies(root, ["directions/desk/beta"]).join("\n"), /duplicates/);
});
