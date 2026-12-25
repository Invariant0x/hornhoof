import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { assertPackagesClean, auditPackages } from "./packages.mjs";
import { translate } from "./fixture-paths.mjs";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(translate(files))) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function makeFixture(t, extraFiles = {}) {
  const root = mkdtempSync(join(tmpdir(), "packages-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFiles(root, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: {
        build: "tsc --noEmit && vite build",
        lint: "oxlint workspace",
      },
      dependencies: {
        react: "^19.0.0",
      },
      devDependencies: {
        "@types/react": "^19.0.0",
        oxlint: "^1.0.0",
        typescript: "^6.0.0",
        vite: "^8.0.0",
        vitest: "^4.0.0",
      },
      imports: {
        "#controls": "./shared/ui/controls.tsx",
      },
    }),
    "tsconfig.json": JSON.stringify({
      compilerOptions: {
        types: ["vite/client"],
        paths: { "@contract": ["./shared/contract.ts"] },
      },
    }),
    "vite.config.mjs": 'import { defineConfig } from "vite";\nexport default defineConfig({});\n',
    "Cargo.toml": '[workspace]\nmembers = ["core", "src/app/server"]\n',
    "src/platform/core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\n',
    "src/platform/core/src/lib.rs": "pub fn ok() -> bool { true }\n",
    "src/app/server/Cargo.toml": [
      "[package]",
      'name = "app-server"',
      'version = "0.1.0"',
      "[dependencies]",
      'app-core = { path = "../../platform/core" }',
      'serde = "1"',
      "[build-dependencies]",
      'serde_json = "1"',
    ].join("\n"),
    "src/app/server/build.rs": "fn main() { let _ = serde_json::json!({}); }\n",
    "src/app/server/src/main.rs": "use app_core::ok;\nfn main() { let _ = ok(); }\n#[test]\nfn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(\"d\"); }\n",
    "shared/contract.ts": "export type Feature = { id: string };\n",
    "shared/ui/controls.tsx": 'import { useState } from "react";\nexport const C = () => useState(0);\n',
    "shared/features/alpha/feature.json": JSON.stringify({ title: "Alpha", acceptance: ["ok"] }),
    "shared/features/alpha/api.rs": "use serde::Serialize;\n#[derive(Serialize)] struct R { ok: bool }\n",
    "shared/features/alpha/view.tsx": 'import type { Feature } from "@contract";\nimport { C } from "#controls";\nexport default function V(_p: Feature) { void C; return null; }\n',
    "shared/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    ...extraFiles,
  });
  return root;
}

test("current repository passes npm and Cargo package audit without false positives", () => {
  const result = assertPackagesClean({ root: repoRoot });
  assert.equal(result.ok, true);
  assert.ok(result.npm.dependencies.includes("react"));
  assert.ok(result.npm.dependencies.includes("three"));
  assert.ok(result.cargo.members.some((m) => m.member === "src/platform/core" && m.dependencies.length === 0));
  assert.ok(result.cargo.members.some((m) => m.member === "src/app/server"));
});

test("rejects unused npm dependencies, unused devDependencies and orphan @types packages", (t) => {
  const clean = makeFixture(t);
  assert.doesNotThrow(() => assertPackagesClean({ root: clean }));

  const unusedDep = makeFixture(t, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: { build: "tsc --noEmit && vite build", lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0", lodash: "^4.17.21" },
      devDependencies: { "@types/react": "^19.0.0", oxlint: "^1", typescript: "^6", vite: "^8", vitest: "^4" },
    }),
  });
  assert.throws(() => assertPackagesClean({ root: unusedDep }), /superfluous unused package: lodash/);

  const unusedDev = makeFixture(t, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: { build: "tsc --noEmit && vite build", lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0" },
      devDependencies: { "@types/react": "^19.0.0", oxlint: "^1", typescript: "^6", vite: "^8", vitest: "^4", prettier: "^3" },
    }),
  });
  assert.throws(() => assertPackagesClean({ root: unusedDev }), /superfluous unused package: prettier/);

  const orphanTypes = makeFixture(t, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: { build: "tsc --noEmit && vite build", lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0" },
      devDependencies: { "@types/react": "^19.0.0", "@types/lodash": "^4.0.0", oxlint: "^1", typescript: "^6", vite: "^8", vitest: "^4" },
    }),
  });
  assert.throws(() => assertPackagesClean({ root: orphanTypes }), /superfluous unused package: @types\/lodash/);
});

test("rejects undeclared phantom npm packages and devDependencies imported in runtime code", (t) => {
  const phantomRuntime = makeFixture(t, {
    "shared/features/alpha/view.tsx": 'import axios from "axios";\nexport default function V() { void axios; return null; }\n',
  });
  assert.throws(() => assertPackagesClean({ root: phantomRuntime }), /undeclared npm package in production code: axios/);

  const devInRuntime = makeFixture(t, {
    "shared/features/alpha/view.tsx": 'import { expect } from "vitest";\nexport default function V() { void expect; return null; }\n',
  });
  assert.throws(() => assertPackagesClean({ root: devInRuntime }), /devDependencies package is imported in production code: vitest/);

  const phantomTest = makeFixture(t, {
    "shared/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\nimport { z } from "zod";\ntest("ok", () => expect(Boolean(z)).toBe(true));\n',
  });
  assert.throws(() => assertPackagesClean({ root: phantomTest }), /undeclared npm package in a dev\/test file: zod/);
});

test("rejects unused Cargo crates and external dependencies in core/Cargo.toml", (t) => {
  const unusedServerCrate = makeFixture(t, {
    "src/app/server/Cargo.toml": [
      "[package]",
      'name = "app-server"',
      'version = "0.1.0"',
      "[dependencies]",
      'app-core = { path = "../../platform/core" }',
      'serde = "1"',
      'unused-extra = "0.1"',
      "[build-dependencies]",
      'serde_json = "1"',
    ].join("\n"),
  });
  const serverRes = auditPackages({ root: unusedServerCrate });
  assert.equal(serverRes.ok, false);
  assert.match(serverRes.errors.join("\n"), /superfluous unused Rust package: unused-extra/);

  const unusedBuildCrate = makeFixture(t, {
    "src/app/server/Cargo.toml": [
      "[package]",
      'name = "app-server"',
      'version = "0.1.0"',
      "[dependencies]",
      'app-core = { path = "../../platform/core" }',
      'serde = "1"',
      "[build-dependencies]",
      'serde_json = "1"',
      'extra-build = "1"',
    ].join("\n"),
  });
  assert.throws(() => assertPackagesClean({ root: unusedBuildCrate }), /build-dependencies.*extra-build/);

  const coreDep = makeFixture(t, {
    "Cargo.toml": '[workspace]\nmembers = ["src/platform/core"]\n',
    "src/platform/core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\n[dependencies]\nserde = "1"\n',
    "src/platform/core/src/lib.rs": "use serde::Serialize;\n#[derive(Serialize)] pub struct X;\n",
  });
  assert.throws(() => assertPackagesClean({ root: coreDep }), /standard library.*serde/);
});

test("blocks test-support feature leakage outside [dev-dependencies] while allowing dev-dependencies and feature declarations", (t) => {
  const baseWithPlatform = (serverCargo) => ({
    "Cargo.toml": '[workspace]\nmembers = ["src/platform/core", "src/platform/server", "src/app/server"]\n',
    "src/platform/server/Cargo.toml": [
      "[package]",
      'name = "app-platform"',
      'version = "0.1.0"',
      "[features]",
      "test-support = []",
    ].join("\n"),
    "src/platform/core/src/lib.rs": "pub fn ok() -> bool { true }\n#[test]\nfn built_from_the_tree_under_check() { tree::assert_built_in_checked_tree(\"d\"); }\n",
    "src/platform/server/src/lib.rs": "pub fn p() {}\n#[test]\nfn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(\"d\"); }\n",
    "src/app/server/Cargo.toml": serverCargo,
    "src/app/server/src/main.rs": "use app_core::ok;\nuse app_platform::p;\nfn main() { let _ = ok(); p(); }\n#[test]\nfn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(\"d\"); }\n",
  });

  // Positive control: feature declaration in app-platform + activation in [dev-dependencies] passes
  const allowedDev = makeFixture(t, baseWithPlatform([
    "[package]",
    'name = "app-server"',
    'version = "0.1.0"',
    "[dependencies]",
    'app-core = { path = "../../platform/core" }',
    'app-platform = { path = "../../platform/server" }',
    'serde = "1"',
    "[dev-dependencies]",
    'app-platform = { path = "../../platform/server", features = ["test-support"] }',
    "[build-dependencies]",
    'serde_json = "1"',
  ].join("\n")));
  assert.doesNotThrow(() => assertPackagesClean({ root: allowedDev }));

  // Negative controls: inline table, dotted section, build-dependencies, multi-line default features, crate-scoped feature
  const cases = [
    {
      label: "dependencies inline table",
      sectionRe: /src\/app\/server\/Cargo\.toml.*dependencies/,
      cargo: [
        "[package]",
        'name = "app-server"',
        'version = "0.1.0"',
        "[dependencies]",
        'app-core = { path = "../../platform/core" }',
        'app-platform = { path = "../../platform/server", features = ["test-support"] }',
        'serde = "1"',
        "[build-dependencies]",
        'serde_json = "1"',
      ].join("\n"),
    },
    {
      label: "dependencies dotted section",
      sectionRe: /src\/app\/server\/Cargo\.toml.*dependencies\.app-platform/,
      cargo: [
        "[package]",
        'name = "app-server"',
        'version = "0.1.0"',
        "[dependencies]",
        'app-core = { path = "../../platform/core" }',
        'serde = "1"',
        "[dependencies.app-platform]",
        'path = "../../platform/server"',
        "features = [",
        '  "test-support",',
        "]",
        "[build-dependencies]",
        'serde_json = "1"',
      ].join("\n"),
    },
    {
      label: "build-dependencies",
      sectionRe: /src\/app\/server\/Cargo\.toml.*build-dependencies/,
      cargo: [
        "[package]",
        'name = "app-server"',
        'version = "0.1.0"',
        "[dependencies]",
        'app-core = { path = "../../platform/core" }',
        'app-platform = { path = "../../platform/server" }',
        'serde = "1"',
        "[build-dependencies]",
        'serde_json = "1"',
        'app-platform = { path = "../../platform/server", features = ["test-support"] }',
      ].join("\n"),
    },
    {
      label: "features default bare test-support",
      sectionRe: /src\/app\/server\/Cargo\.toml.*features/,
      cargo: [
        "[package]",
        'name = "app-server"',
        'version = "0.1.0"',
        "[features]",
        "default = [",
        '  "test-support",',
        "]",
        "[dependencies]",
        'app-core = { path = "../../platform/core" }',
        'app-platform = { path = "../../platform/server" }',
        'serde = "1"',
        "[build-dependencies]",
        'serde_json = "1"',
      ].join("\n"),
    },
    {
      label: "features default crate-prefixed test-support",
      sectionRe: /src\/app\/server\/Cargo\.toml.*features/,
      cargo: [
        "[package]",
        'name = "app-server"',
        'version = "0.1.0"',
        "[features]",
        'default = ["app-platform/test-support"]',
        "[dependencies]",
        'app-core = { path = "../../platform/core" }',
        'app-platform = { path = "../../platform/server" }',
        'serde = "1"',
        "[build-dependencies]",
        'serde_json = "1"',
      ].join("\n"),
    },
  ];

  for (const tc of cases) {
    const fixture = makeFixture(t, baseWithPlatform(tc.cargo));
    const res = auditPackages({ root: fixture });
    assert.equal(res.ok, false, `expected failure for ${tc.label}`);
    assert.match(res.errors.join("\n"), tc.sectionRe, `expected file & section in error for ${tc.label}`);
    assert.match(res.errors.join("\n"), /test-support/, `expected test-support mention for ${tc.label}`);
  }
});

test("every crate of the workspace carries the anchor test of the tree under check", (t) => {
  // The fixture's server crate has its anchor; core is not a member here ("core" names no folder).
  assert.equal(auditPackages({ root: makeFixture(t) }).ok, true);

  const anchor = "#[test]\nfn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(\"d\"); }\n";
  const members = '[workspace]\nmembers = ["src/platform/core", "src/app/server", "src/app/tool"]\n';
  const tool = {
    "src/app/tool/Cargo.toml": '[package]\nname = "tool"\nversion = "0.1.0"\n',
    "src/app/tool/src/main.rs": "fn main() {}\n",
  };
  // A member without the anchor, one that names it only in a comment or a string, and a test of that name that
  // compares nothing, are refused.
  for (const main of [
    "fn main() {}\n",
    "fn main() {}\n// fn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(x) }\n",
    'fn main() { let _ = "built_from_the_tree_under_check assert_built_in_checked_tree"; }\n',
    "fn main() {}\n#[test]\nfn built_from_the_tree_under_check() {}\n",
  ]) {
    const root = makeFixture(t, {
      "Cargo.toml": members,
      "src/platform/core/src/lib.rs": "pub fn ok() -> bool { true }\n#[test]\nfn built_from_the_tree_under_check() { tree::assert_built_in_checked_tree(\"d\"); }\n",
      ...tool,
      "src/app/tool/src/main.rs": main,
    });
    const result = auditPackages({ root });
    assert.equal(result.ok, false, main);
    assert.deepEqual(
      result.errors.filter((e) => e.includes("anchor")),
      ["src/app/tool: no tree anchor test (#[test] fn built_from_the_tree_under_check with app_core::tree::assert_built_in_checked_tree in src/main.rs)"],
    );
  }
  // The anchor in a library root is accepted.
  const fine = makeFixture(t, {
    "Cargo.toml": members,
    "src/platform/core/src/lib.rs": "pub fn ok() -> bool { true }\n" + anchor,
    "src/app/tool/Cargo.toml": '[package]\nname = "tool"\nversion = "0.1.0"\n',
    "src/app/tool/src/lib.rs": "#[test]\nfn built_from_the_tree_under_check() { app_core::tree::assert_built_in_checked_tree(\"d\"); }\n",
  });
  assert.deepEqual(auditPackages({ root: fine }).errors.filter((e) => e.includes("anchor")), []);
});
