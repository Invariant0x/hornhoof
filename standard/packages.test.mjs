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
        "#controls": "./workspace/ui/controls.tsx",
      },
    }),
    "tsconfig.json": JSON.stringify({
      compilerOptions: {
        types: ["vite/client"],
        paths: { "@contract": ["./workspace/contract.ts"] },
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
    "src/app/server/src/main.rs": "use app_core::ok;\nfn main() { let _ = ok(); }\n",
    "workspace/contract.ts": "export type Feature = { id: string };\n",
    "workspace/ui/controls.tsx": 'import { useState } from "react";\nexport const C = () => useState(0);\n',
    "workspace/features/alpha/feature.json": JSON.stringify({ title: "Alpha", acceptance: ["ok"] }),
    "workspace/features/alpha/api.rs": "use serde::Serialize;\n#[derive(Serialize)] struct R { ok: bool }\n",
    "workspace/features/alpha/view.tsx": 'import type { Feature } from "@contract";\nimport { C } from "#controls";\nexport default function V(_p: Feature) { void C; return null; }\n',
    "workspace/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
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
  assert.throws(() => assertPackagesClean({ root: unusedDep }), /лишний неиспользуемый пакет: lodash/);

  const unusedDev = makeFixture(t, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: { build: "tsc --noEmit && vite build", lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0" },
      devDependencies: { "@types/react": "^19.0.0", oxlint: "^1", typescript: "^6", vite: "^8", vitest: "^4", prettier: "^3" },
    }),
  });
  assert.throws(() => assertPackagesClean({ root: unusedDev }), /лишний неиспользуемый пакет: prettier/);

  const orphanTypes = makeFixture(t, {
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      scripts: { build: "tsc --noEmit && vite build", lint: "oxlint workspace" },
      dependencies: { react: "^19.0.0" },
      devDependencies: { "@types/react": "^19.0.0", "@types/lodash": "^4.0.0", oxlint: "^1", typescript: "^6", vite: "^8", vitest: "^4" },
    }),
  });
  assert.throws(() => assertPackagesClean({ root: orphanTypes }), /лишний неиспользуемый пакет: @types\/lodash/);
});

test("rejects undeclared phantom npm packages and devDependencies imported in runtime code", (t) => {
  const phantomRuntime = makeFixture(t, {
    "workspace/features/alpha/view.tsx": 'import axios from "axios";\nexport default function V() { void axios; return null; }\n',
  });
  assert.throws(() => assertPackagesClean({ root: phantomRuntime }), /необъявленный npm-пакет в рабочем коде: axios/);

  const devInRuntime = makeFixture(t, {
    "workspace/features/alpha/view.tsx": 'import { expect } from "vitest";\nexport default function V() { void expect; return null; }\n',
  });
  assert.throws(() => assertPackagesClean({ root: devInRuntime }), /devDependencies импортирован в рабочем коде: vitest/);

  const phantomTest = makeFixture(t, {
    "workspace/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\nimport { z } from "zod";\ntest("ok", () => expect(Boolean(z)).toBe(true));\n',
  });
  assert.throws(() => assertPackagesClean({ root: phantomTest }), /необъявленный npm-пакет в dev\/тестовом файле: zod/);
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
  assert.match(serverRes.errors.join("\n"), /лишний неиспользуемый пакет Rust: unused-extra/);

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
  assert.throws(() => assertPackagesClean({ root: coreDep }), /стандартной библиотеки.*serde/);
});
