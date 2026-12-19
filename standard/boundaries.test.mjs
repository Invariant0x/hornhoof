import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { validateBoundaries, validateCore, validateSlice } from "./boundaries.mjs";
import { discover } from "./slices.mjs";
import { canonical, translate } from "./fixture-paths.mjs";

const checkCli = fileURLToPath(new URL("./check.mjs", import.meta.url));
const repoRoot = fileURLToPath(new URL("..", import.meta.url));

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(translate(files))) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function makeFixture(t, extraFiles = {}) {
  const root = mkdtempSync(join(tmpdir(), "boundaries-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFiles(root, {
    "project.json": JSON.stringify({ project_id: "p-fixture-1a2b3c", title: "Fixture", owner: "captain", kind: "web-server", targets: ["web", "server"] }),
    "package.json": JSON.stringify({
      name: "fixture",
      type: "module",
      dependencies: {
        react: "^19.0.0",
        three: "^0.187.0",
        "@xterm/xterm": "5.5.0",
      },
      devDependencies: {
        vitest: "^4.0.0",
      },
      imports: {
        "#controls": "./workspace/ui/controls.tsx",
        "#api": "./workspace/api.ts",
        "#storage": "./workspace/storage.ts",
        "#locale": "./workspace/ui/locale.tsx",
      },
    }),
    "tsconfig.json": JSON.stringify({
      compilerOptions: {
        paths: { "@contract": ["./workspace/contract.ts"] },
      },
    }),
    "core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\nedition = "2024"\n',
    "core/src/lib.rs": "pub fn ok() -> bool { true }\n",
    "workspace/contract.ts": "export type Feature = { id: string; title: string; endpoint: string };\n",
    "workspace/api.ts": "export function api() { return Promise.resolve({}); }\n",
    "workspace/storage.ts": "export function read() { return null; }\n",
    "workspace/ui/controls.tsx": "export function Button() { return null; }\n",
    "workspace/ui/locale.tsx": "export function useLocale() { return { language: 'en' }; }\n",
    "workspace/main.tsx": [
      'import type { Feature } from "./contract";',
      'const loaders = import.meta.glob(["/workspace/features/*/view.tsx", "/worlds/*/features/*/view.tsx"]);',
      "export { loaders };",
      "export type { Feature };",
    ].join("\n"),
    "workspace/features/alpha/feature.json": JSON.stringify({ title: "Alpha", acceptance: ["Alpha works"] }),
    "workspace/features/alpha/api.rs": "pub(super) fn router() {}\n",
    "workspace/features/alpha/view.tsx": 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
    "workspace/features/alpha/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    "workspace/features/beta/feature.json": JSON.stringify({ title: "Beta", acceptance: ["Beta works"] }),
    "workspace/features/beta/api.rs": "pub(super) fn router() {}\n",
    "workspace/features/beta/secret.ts": "export const secret = 42;\nexport type Secret = number;\n",
    "workspace/features/beta/secret.css": ".secret { color: red; }\n",
    "workspace/features/beta/secret.module.css": ".secret { color: red; }\n",
    "workspace/features/beta/secret.txt": "classified\n",
    "workspace/features/beta/view.tsx": 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
    "workspace/features/beta/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    ...extraFiles,
  });
  return root;
}

test("current repository passes full, core and per-slice validation without false positives", () => {
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: repoRoot }));
  assert.doesNotThrow(() => validateCore({ root: repoRoot }));
  for (const id of discover(repoRoot)) {
    assert.doesNotThrow(() => validateSlice(id, { root: repoRoot }), `slice ${id}`);
  }
});

test("valid slice imports, CSS, Rust, internal symlinks and absent slices pass", (t) => {
  const root = makeFixture(t, {
    "workspace/features/alpha/local.ts": "export type Local = { ok: true };\nexport const local = 1;\n",
    "workspace/features/alpha/helper.mjs": 'import { local } from "./local.ts";\nexport const value = local;\n',
    "workspace/features/alpha/sub/nested.ts": [
      'import { local } from "../local";',
      'export type { Feature } from "@contract";',
      'export { type Local } from "../local";',
      'export type Ref = import("@contract").Feature;',
      "export const lazy = () => import('../local');",
      "export const n = local;",
    ].join("\n"),
    "workspace/features/alpha/tokens.css": ":root { --accent: #fff; }\n",
    "workspace/features/alpha/base.module.css": ".base { color: var(--accent); }\n",
    "workspace/features/alpha/view.module.css": [
      '/* @import "../beta/secret.css"; composes: x from "../beta/secret.module.css"; */',
      '@import "./tokens.css";',
      '@import "tokens.css";',
      '@import "@xterm/xterm/css/xterm.css";',
      ".btn {",
      '  content: "@import \'../beta/secret.css\'";',
      '  composes: base from "./base.module.css";',
      "  composes: localClass;",
      "  composes: globalClass from global;",
      '  background: url("./assets/pic.png");',
      "  clip-path: url(#clip);",
      '  mask-image: url("data:image/svg+xml,<svg/>");',
      "}",
    ].join("\n"),
    "workspace/features/alpha/assets/pic.png": "png",
    "workspace/features/alpha/data.txt": "hello",
    "workspace/features/alpha/part.rs": "pub fn part() -> &'static str { include_str!(\"data.txt\") }\n",
    "workspace/features/alpha/sub/child.rs": '#[path = "../part.rs"]\nmod p;\n',
    "workspace/features/alpha/api.rs": [
      '// #[path = "../beta/api.rs"] include_str!("../beta/secret.txt")',
      '/* outer /* inner #[path = "../beta/api.rs"] */ include!("../beta/api.rs") */',
      '#[path = "part.rs"]',
      "mod part;",
      '#[path = "sub/child.rs"]',
      "mod child;",
      'const FAKE: &str = r#"#[path = "../beta/api.rs"] include_str!("../beta/secret.txt")"#;',
      'const DATA: &str = include_str!(concat!("./", "data.txt"));',
      'const BYTES: &[u8] = include_bytes!("./assets/pic.png");',
      "use app_platform::storage::Store;",
      "use app_core::FeatureId;",
      "pub(super) fn router() { let _ = (FAKE, DATA, BYTES); }",
    ].join("\n"),
    "workspace/features/alpha/view.tsx": [
      'import { useState } from "react";',
      'import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";',
      'import { Button } from "#controls";',
      'import { useLocale } from "#locale";',
      'import { api } from "#api";',
      'import { read } from "#storage";',
      'import type { Feature } from "@contract";',
      'import { type Feature as F2 } from "@contract";',
      'import pic from "./assets/pic.png?url";',
      'import styles from "./view.module.css";',
      'import { value } from "./helper.mjs";',
      'import { n } from "./sub/nested";',
      "export default function View(_p: Feature & Partial<F2>) {",
      "  void [useState, GLTFLoader, Button, useLocale, api, pic, styles, value, n];",
      "  return null;",
      "}",
    ].join("\n"),
  });
  // Valid internal symlink pointing inside the same slice
  symlinkSync("local.ts", join(root, canonical("workspace/features/alpha/local-link.ts")));

  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
  assert.doesNotThrow(() => validateSlice("workspace/alpha", { root }));

  // Compatibility when slices are absent from branch (remove all slices)
  rmSync(join(root, canonical("workspace/features/alpha")), { recursive: true, force: true });
  rmSync(join(root, canonical("workspace/features/beta")), { recursive: true, force: true });
  assert.deepEqual(discover(root), []);
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
});

test("rejects TS/TSX/JS cross-slice imports, type reexports, dynamic imports, aliases and absolute paths", (t) => {
  const cases = [
    ["relative TS import", "workspace/features/alpha/bad.ts", 'import { secret } from "../beta/secret";\nexport { secret };'],
    ["relative JS import", "workspace/features/alpha/bad.js", 'import { secret } from "../beta/secret.ts";\nexport { secret };'],
    ["relative MJS import", "workspace/features/alpha/bad.mjs", 'import { secret } from "../beta/secret.ts";\nexport { secret };'],
    ["relative CJS require", "workspace/features/alpha/bad.cjs", 'module.exports = require("../beta/secret");'],
    ["relative JSX import", "workspace/features/alpha/bad.jsx", 'import { secret } from "../beta/secret";\nexport const X = () => secret;'],
    ["type reexport escape", "workspace/features/alpha/bad.ts", 'export type { Secret } from "../beta/secret";'],
    ["inline type reexport escape", "workspace/features/alpha/bad.ts", 'export { type Secret } from "../beta/secret";'],
    ["star reexport escape", "workspace/features/alpha/bad.ts", 'export * from "../beta/secret";'],
    ["ImportTypeNode escape", "workspace/features/alpha/bad.ts", 'export type S = import("../beta/secret").Secret;'],
    ["dynamic import string literal", "workspace/features/alpha/bad.ts", 'export const load = () => import("../beta/secret");'],
    ["dynamic import template literal", "workspace/features/alpha/bad.ts", "export const load = () => import(`../beta/secret`);"],
    ["dynamic import concat literal", "workspace/features/alpha/bad.ts", 'export const load = () => import("../beta/" + "secret");'],
    ["dynamic import escaping template head", "workspace/features/alpha/bad.ts", "export const load = (n: string) => import(`../beta/${n}`);"],
    ["dynamic import empty template head", "workspace/features/alpha/bad.ts", "export const load = (p: string) => import(`${p}`);"],
    ["dynamic import computed variable", "workspace/features/alpha/bad.ts", "export const load = (p: string) => import(p);"],
    ["dynamic import absolute path", "workspace/features/alpha/bad.ts", 'export const load = () => import("/workspace/features/beta/secret");'],
    ["direct POSIX absolute path", "workspace/features/alpha/bad.ts", 'import { secret } from "/workspace/features/beta/secret";\nexport { secret };'],
    ["Vite /@fs absolute path", "workspace/features/alpha/bad.ts", 'import x from "/@fs/tmp/outside.ts";\nexport { x };'],
    ["file:// URL scheme", "workspace/features/alpha/bad.ts", 'import x from "file:///tmp/outside.ts";\nexport { x };'],
    ["Windows absolute path", "workspace/features/alpha/bad.ts", 'import x from "C:\\\\workspace\\\\secret.ts";\nexport { x };'],
    ["bare workspace path", "workspace/features/alpha/bad.ts", 'import { secret } from "workspace/features/beta/secret";\nexport { secret };'],
    ["undeclared alias", "workspace/features/alpha/bad.ts", 'import { secret } from "@/beta/secret";\nexport { secret };'],
    ["disallowed # subpath", "workspace/features/alpha/bad.ts", 'import x from "#secret";\nexport { x };'],
    ["disallowed #controls subpath", "workspace/features/alpha/bad.ts", 'import x from "#controls/internal";\nexport { x };'],
    ["#storage with query smuggling", "workspace/features/alpha/bad.ts", 'import x from "#storage?raw";\nexport { x };'],
    ["#storage subpath", "workspace/features/alpha/bad.ts", 'import x from "#storage/internal";\nexport { x };'],
    ["#api with query smuggling", "workspace/features/alpha/bad.ts", 'import x from "#api?raw";\nexport { x };'],
    ["@contract value import", "workspace/features/alpha/bad.ts", 'import { Feature } from "@contract";\nexport type F = Feature;'],
    ["@contract namespace value import", "workspace/features/alpha/bad.ts", 'import * as C from "@contract";\nexport { C };'],
    ["@contract side-effect import", "workspace/features/alpha/bad.ts", 'import "@contract";'],
    ["@contract value reexport", "workspace/features/alpha/bad.ts", 'export { Feature } from "@contract";'],
    ["@contract star value reexport", "workspace/features/alpha/bad.ts", 'export * from "@contract";'],
    ["@contract dynamic import", "workspace/features/alpha/bad.ts", 'export const load = () => import("@contract");'],
    ["@contract subpath", "workspace/features/alpha/bad.ts", 'import type { X } from "@contract/extra";\nexport type Y = X;'],
    ["npm subpath traversal", "workspace/features/alpha/bad.ts", 'import x from "three/../../workspace/api";\nexport { x };'],
    ["import.meta.glob escape", "workspace/features/alpha/bad.ts", 'export const g = import.meta.glob("../beta/*.ts");'],
    ["import.meta.glob absolute", "workspace/features/alpha/bad.ts", 'export const g = import.meta.glob("/workspace/features/*/view.tsx");'],
    ["new URL import.meta.url escape", "workspace/features/alpha/bad.ts", 'export const u = new URL("../beta/secret.txt", import.meta.url);'],
    ["triple-slash reference escape", "workspace/features/alpha/bad.ts", '/// <reference path="../beta/secret.ts" />\nexport const x = 1;'],
  ];

  for (const [name, file, content] of cases) {
    const root = makeFixture(t, { [file]: content });
    assert.throws(() => validateSlice("workspace/alpha", { root }), /workspace\/alpha/, `expected rejection: ${name}`);
  }
});

test("rejects Vite and tsconfig aliases even when shadowing declared packages", (t) => {
  const root = makeFixture(t, {
    "vite.config.mjs": [
      "export default {",
      "  resolve: {",
      '    alias: [{ find: "@beta", replacement: "/workspace/features/beta" }, { find: "react", replacement: "/workspace/features/beta/secret.ts" }],',
      "  },",
      "};",
    ].join("\n"),
    "workspace/features/alpha/bad.ts": 'import x from "react";\nexport { x };\n',
  });
  assert.throws(() => validateSlice("workspace/alpha", { root }), /псевдоним/);

  const rootTs = makeFixture(t, {
    "tsconfig.json": JSON.stringify({
      compilerOptions: {
        paths: { "@contract": ["./workspace/contract.ts"], "@beta/*": ["./workspace/features/beta/*"] },
      },
    }),
    "workspace/features/alpha/bad.ts": 'import { secret } from "@beta/secret";\nexport { secret };\n',
  });
  assert.throws(() => validateSlice("workspace/alpha", { root: rootTs }), /псевдоним/);
});

test("rejects CSS @import, composes and url() paths escaping the slice", (t) => {
  const cases = [
    ["@import relative escape", '@import "../beta/secret.css";'],
    ["@import url() relative escape", '@import url("../beta/secret.css");'],
    ["@import unquoted url() escape", "@import url(../beta/secret.css) screen;"],
    ["@import absolute path", '@import "/workspace/features/beta/secret.css";'],
    ["@import alias", '@import "@beta/secret.css";'],
    ["@import bare repo path", '@import "workspace/features/beta/secret.css";'],
    ["composes relative escape", '.a { composes: secret from "../beta/secret.module.css"; }'],
    ["composes multiline escape", '.a {\n  composes:\n    secret\n    from "../beta/secret.module.css"\n}'],
    ["composes absolute path", '.a { composes: secret from "/workspace/features/beta/secret.module.css"; }'],
    ["composes alias", '.a { composes: secret from "@beta/secret.module.css"; }'],
    ["url() relative escape", '.a { background: url("../beta/secret.txt"); }'],
    ["url() absolute path", '.a { background: url("/workspace/features/beta/secret.txt"); }'],
  ];

  for (const [name, css] of cases) {
    const root = makeFixture(t, { "workspace/features/alpha/bad.module.css": css });
    assert.throws(() => validateSlice("workspace/alpha", { root }), /workspace\/alpha\/\S*bad\.module\.css/, `expected CSS rejection: ${name}`);
  }
});

test("rejects Rust #[path], cfg_attr(path), include* macros and cross-slice module refs", (t) => {
  const cases = [
    ["#[path] relative escape", '#[path = "../beta/api.rs"]\nmod beta;\n'],
    ["#[path] raw string escape", '#[path = r#"../beta/api.rs"#]\nmod beta;\n'],
    ["#[path] hex escape", '#[path = "\\x2e\\x2e/../beta/logic/api.rs"]\nmod beta;\n'],
    ["#[path] absolute path", '#[path = "/tmp/outside.rs"]\nmod outside;\n'],
    ["#[cfg_attr(test, path = ...)] escape", '#[cfg_attr(test, path = "../beta/api.rs")]\nmod beta;\n'],
    ["include! escape", 'include!("../beta/api.rs");\n'],
    ["include_str! escape", 'const S: &str = include_str!("../beta/secret.txt");\n'],
    ["include_bytes! bracket escape", 'const B: &[u8] = include_bytes!["../beta/secret.txt"];\n'],
    ["std::include_str! escape", 'const S: &str = std::include_str!("../beta/secret.txt");\n'],
    ["include!(concat!) escape", 'include!(concat!("../beta/", "api.rs"));\n'],
    ["include!(concat!(env!())) dynamic", 'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../workspace/features/beta/api.rs"));\n'],
    ["cross-slice crate::workspace_in_*", "use crate::workspace_in_beta::api;\n"],
    ["cross-slice unqualified workspace_in_*::", "pub fn leak() { workspace_in_beta::api::router(); }\n"],
    ["cross-slice worlds_in_*::", "use worlds_in_ship_in_flight::api;\n"],
    ["disallowed server internal crate::sessions", "use crate::sessions::Sessions;\n"],
    ["disallowed server internal crate::frontend", "use crate::frontend::readiness;\n"],
    ["root super::super:: escape", "use super::super::storage::Store;\n"],
  ];

  for (const [name, rs] of cases) {
    const root = makeFixture(t, { "workspace/features/alpha/api.rs": rs });
    assert.throws(() => validateSlice("workspace/alpha", { root }), /workspace\/alpha\/\S*api\.rs/, `expected Rust rejection: ${name}`);
  }
});

test("a slice reads a neighbour's contract/ with include_str!, and nothing else of it", (t) => {
  const contract = { "workspace/features/beta/contract/chat.json": '{"fields":["message"]}\n' };
  const ok = makeFixture(t, {
    ...contract,
    "workspace/features/alpha/api.rs": 'const C: &str = include_str!("../beta/contract/chat.json");\n',
  });
  assert.doesNotThrow(() => validateSlice("workspace/alpha", { root: ok }));
  const cases = [
    ["include_str! of a neighbour's logic", 'const S: &str = include_str!("../beta/api.rs");\n'],
    ["#[path] into a neighbour's contract", '#[path = "../beta/contract/chat.json"]\nmod chat;\n'],
    ["include! of a neighbour's contract", 'include!("../beta/contract/chat.json");\n'],
  ];
  for (const [name, rs] of cases) {
    const root = makeFixture(t, { ...contract, "workspace/features/alpha/api.rs": rs });
    assert.throws(() => validateSlice("workspace/alpha", { root }), /workspace\/alpha\/\S*api\.rs/, `expected Rust rejection: ${name}`);
  }
});

test("super:: climbs to the slice's module and never past it, from inline and mounted modules (Neon M01 BLOCKER-3)", (t) => {
  const escapes = {
    "inline mod tests (P4)": { "src/slices/alpha/logic/api.rs": "mod tests { use super::super::super::sessions::Sessions; }\n" },
    "two inline levels": { "src/slices/alpha/logic/api.rs": "mod a { mod b { use super::super::super::super::frontend::x; } }\n" },
    "mounted test file": {
      "src/slices/alpha/logic/api.rs": '#[cfg(test)]\n#[path = "../tests/api_tests.rs"]\nmod tests;\n',
      "src/slices/alpha/tests/api_tests.rs": "use super::super::super::sessions::Sessions;\n",
    },
    "file nobody mounts counts as a root file": { "src/slices/alpha/logic/stray.rs": "use super::super::sessions::Sessions;\n" },
  };
  for (const [name, files] of Object.entries(escapes)) {
    const root = makeFixture(t, files);
    assert.throws(() => validateSlice("workspace/alpha", { root }), (e) => /выходит за модуль среза/.test(e.message) && !/за пределы границы/.test(e.message), `expected rejection: ${name}`);
  }
  const ok = makeFixture(t, {
    "src/slices/alpha/logic/api.rs": 'pub(super) fn router() {}\nfn own() {}\nmod tests { use super::super::boot; use super::own; }\n#[cfg(test)]\n#[path = "../tests/api_tests.rs"]\nmod more;\nmod part;\n',
    "src/slices/alpha/tests/api_tests.rs": "use super::super::boot;\nmod inner { use super::super::super::boot; }\n",
    "src/slices/alpha/logic/part.rs": "use super::super::boot;\n",
  });
  assert.doesNotThrow(() => validateSlice("workspace/alpha", { root: ok }));
});

test("rejects symlinks to outside and physical path escapes across TS, CSS, Rust and slice roots", (t) => {
  // 1. Symlinked TS file inside slice pointing to another slice
  {
    const root = makeFixture(t, {
      "workspace/features/alpha/use-link.ts": 'import { secret } from "./link";\nexport { secret };\n',
    });
    symlinkSync(join(root, canonical("workspace/features/beta/secret.ts")), join(root, canonical("workspace/features/alpha/link.ts")));
    assert.throws(() => validateSlice("workspace/alpha", { root }), /симлинк|физический путь/);
  }

  // 2. Symlinked directory inside slice pointing outside
  {
    const root = makeFixture(t);
    symlinkSync(join(root, canonical("workspace/features/beta")), join(root, canonical("workspace/features/alpha/ext")));
    assert.throws(() => validateSlice("workspace/alpha", { root }), /симлинк/);
  }

  // 3. Broken symlink pointing outside slice
  {
    const root = makeFixture(t);
    symlinkSync("../../../beta/ui/web/missing.ts", join(root, canonical("workspace/features/alpha/broken.ts")));
    assert.throws(() => validateSlice("workspace/alpha", { root }), /симлинк/);
  }

  // 4. Symlinked Rust file referenced by #[path]
  {
    const root = makeFixture(t, {
      "workspace/features/alpha/api.rs": '#[path = "linked.rs"]\nmod linked;\n',
    });
    symlinkSync(join(root, canonical("workspace/features/beta/api.rs")), join(root, canonical("workspace/features/alpha/linked.rs")));
    assert.throws(() => validateSlice("workspace/alpha", { root }), /симлинк|физический путь/);
  }

  // 5. Symlinked CSS file referenced by @import
  {
    const root = makeFixture(t, {
      "workspace/features/alpha/local.css": '@import "./linked.css";\n',
    });
    symlinkSync(join(root, canonical("workspace/features/beta/secret.css")), join(root, canonical("workspace/features/alpha/linked.css")));
    assert.throws(() => validateSlice("workspace/alpha", { root }), /симлинк|физический путь/);
  }

  // 6. Symlinked slice directory itself
  {
    const root = makeFixture(t);
    symlinkSync("beta", join(root, canonical("workspace/features/gamma")));
    assert.throws(() => validateSlice("workspace/gamma", { root }), /симлинк/);
    assert.throws(() => validateBoundaries(["all"], { root }), /симлинк/);
  }
});

test("rejects shared index registries and static slice imports from shared workspace files", (t) => {
  const cases = [
    ["workspace/features/index.ts", 'export * from "./alpha/view";\n'],
    ["workspace/features/mod.rs", "mod alpha;\n"],
    ["worlds/ship/features/index.ts", "export const list = [];\n"],
    ["workspace/registry.ts", "export const slices = [];\n"],
    ["workspace/helper.ts", 'import View from "./features/alpha/view";\nexport { View };\n'],
  ];

  for (const [file, content] of cases) {
    const root = makeFixture(t, { [file]: content });
    assert.throws(() => validateBoundaries(["all"], { root }), /реестр|индекс|статически/, `expected registry rejection: ${file}`);
  }

  // Shared file symlink pointing into a slice
  const rootSym = makeFixture(t);
  symlinkSync("../../slices/beta/ui/web/secret.ts", join(rootSym, canonical("workspace/leaked.ts")));
  assert.throws(() => validateBoundaries(["all"], { root: rootSym }), /симлинк/);
});

test("core, single slice and full check share the same validator including CLI check.mjs", (t) => {
  // Core violation caught by validateCore, validateBoundaries(["all"]), AND check.mjs core/all
  const coreCases = [
    ["core #[path] escape", { "core/src/lib.rs": '#[path = "../../workspace/features/beta/api.rs"]\nmod b;\n' }],
    ["core include_str! escape", { "core/src/lib.rs": 'pub const S: &str = include_str!("../../workspace/features/beta/secret.txt");\n' }],
    ["core Cargo.toml path escape", { "core/Cargo.toml": '[package]\nname = "app-core"\n[dependencies]\nbad = { path = "../workspace/features/beta" }\n' }],
    ["core Cargo.toml external crate", { "core/Cargo.toml": '[package]\nname = "app-core"\n[dependencies]\nserde = "1"\n' }],
  ];

  for (const [name, files] of coreCases) {
    const root = makeFixture(t, files);
    assert.throws(() => validateCore({ root }), /core/, `validateCore: ${name}`);
    assert.throws(() => validateBoundaries(["all"], { root }), /core/, `validateBoundaries(all): ${name}`);
  }

  // Core symlink escape
  const coreSym = makeFixture(t);
  symlinkSync(join(coreSym, canonical("workspace/features/beta/api.rs")), join(coreSym, canonical("core/src/link.rs")));
  assert.throws(() => validateCore({ root: coreSym }), /симлинк/);
  assert.throws(() => validateBoundaries(["all"], { root: coreSym }), /симлинк/);

  // CLI check.mjs fails fast through the same validator for core, single slice and all
  const runCheck = (cwd, target) => spawnSync(process.execPath, [checkCli, target], {
    cwd, encoding: "utf8", timeout: 5000,
  });

  const coreFailRoot = makeFixture(t, {
    "core/src/lib.rs": 'pub const S: &str = include_str!("../../workspace/features/beta/secret.txt");\n',
  });
  const coreRes = runCheck(coreFailRoot, "core");
  assert.equal(coreRes.status, 1);
  assert.match(coreRes.stderr, /core\/src\/lib\.rs/);

  const sliceFailRoot = makeFixture(t, {
    "workspace/features/alpha/bad.ts": 'import { Feature } from "@contract";\nexport type F = Feature;\n',
  });
  const sliceRes = runCheck(sliceFailRoot, "workspace/alpha");
  assert.equal(sliceRes.status, 1);
  assert.match(sliceRes.stderr, /@contract/);

  const allRes = runCheck(sliceFailRoot, "all");
  assert.equal(allRes.status, 1);
  assert.match(allRes.stderr, /@contract/);
});

test("rejects cross-world, world-to-workspace and workspace-to-world direct slice imports", (t) => {
  const baseWorldFiles = {
    "worlds/ship/features/flight/feature.json": JSON.stringify({ title: "Flight", acceptance: ["ok"] }),
    "worlds/ship/features/flight/api.rs": "pub(super) fn router() {}\n",
    "worlds/ship/features/flight/view.tsx": 'import type { Feature } from "@contract";\nexport default function V(_p: Feature) { return null; }\n',
    "worlds/ship/features/flight/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    "worlds/ship/features/shipyard/feature.json": JSON.stringify({ title: "Shipyard", acceptance: ["ok"] }),
    "worlds/ship/features/shipyard/api.rs": "pub(super) fn router() {}\n",
    "worlds/ship/features/shipyard/view.tsx": 'import type { Feature } from "@contract";\nexport default function V(_p: Feature) { return null; }\n',
    "worlds/ship/features/shipyard/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
    "worlds/city/features/district/feature.json": JSON.stringify({ title: "District", acceptance: ["ok"] }),
    "worlds/city/features/district/api.rs": "pub(super) fn router() {}\n",
    "worlds/city/features/district/view.tsx": 'import type { Feature } from "@contract";\nexport default function V(_p: Feature) { return null; }\n',
    "worlds/city/features/district/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
  };

  // Sanity: clean multi-world fixture passes
  assert.doesNotThrow(() => validateBoundaries(["all"], { root: makeFixture(t, baseWorldFiles) }));

  const leaks = [
    ["ship/flight -> ship/shipyard", "worlds/ship/features/flight/leak.ts", 'import V from "../shipyard/view";\nexport { V };\n', "worlds/ship/flight"],
    ["ship/flight -> workspace/alpha", "worlds/ship/features/flight/leak.ts", 'import V from "../../../../workspace/features/alpha/view";\nexport { V };\n', "worlds/ship/flight"],
    ["city/district -> ship/flight", "worlds/city/features/district/leak.ts", 'import V from "../../../ship/features/flight/view";\nexport { V };\n', "worlds/city/district"],
    ["workspace/alpha -> worlds/ship/flight", "workspace/features/alpha/leak.ts", 'import V from "../../../worlds/ship/features/flight/view";\nexport { V };\n', "workspace/alpha"],
  ];

  for (const [name, file, content, target] of leaks) {
    const root = makeFixture(t, { ...baseWorldFiles, [file]: content });
    assert.throws(() => validateSlice(target, { root }), /за пределы границы|чужого среза/, `expected rejection: ${name}`);
  }
});

// Slices are tied by two edges: the import of a public entry and the call of an operation the other slice owns
// (app_platform::operations::call(<owner id>, who, "<op>", input); the owner declares the operation in contract/operations.json).
// A ring of either kind, or of both, is an error; an operation nobody declares, and an owner that does not exist, are errors.
const OPS = (names) => JSON.stringify(Object.fromEntries(names.map((name) => [name, { caller: "any", input: {}, output: {} }])));
const callRs = (owner, op) => `pub(super) fn router() {}\nfn go() { let _ = app_platform::operations::call(${owner}, &principal, ${op}, input); }\n`;
const entryOf = (to) => `import Entry from "../../../${to}/ui/web/index";\nvoid Entry;\nexport default function View() { return null; }\n`;
const lines = (root) => { try { validateBoundaries(["all"], { root }); return ""; } catch (error) { return error.message; } };

test("slice cycles: a ring through two operation calls is an error", (t) => {
  const root = makeFixture(t, {
    "workspace/features/alpha/api.rs": callRs('"workspace/beta"', '"ping"'), "workspace/features/alpha/contract/operations.json": OPS(["pong"]),
    "workspace/features/beta/api.rs": callRs('"workspace/alpha"', '"pong"'), "workspace/features/beta/contract/operations.json": OPS(["ping"]),
  });
  assert.match(lines(root), /цикл срезов \(публичные входы и вызовы операций\): alpha → beta → alpha/);
});

test("slice cycles: a ring of an import and an operation call is an error; a chain is not", (t) => {
  const mixed = makeFixture(t, {
    "src/slices/alpha/ui/web/view.tsx": entryOf("beta"), "src/slices/beta/ui/web/index.tsx": "export { default } from \"./view\";\n",
    "workspace/features/beta/api.rs": callRs('"workspace/alpha"', '"pong"'), "workspace/features/alpha/contract/operations.json": OPS(["pong"]),
  });
  assert.match(lines(mixed), /цикл срезов \(публичные входы и вызовы операций\): alpha → beta → alpha/);
  const chain = makeFixture(t, {
    "workspace/features/alpha/api.rs": callRs('"workspace/beta"', '"ping"'), "workspace/features/beta/contract/operations.json": OPS(["ping"]),
  });
  assert.equal(lines(chain), "");
});

test("operation calls: an operation no slice declares and an owner that does not exist are errors; a constant owner is read", (t) => {
  const unknownOp = makeFixture(t, { "workspace/features/alpha/api.rs": callRs('"workspace/beta"', '"nope"'), "workspace/features/beta/contract/operations.json": OPS(["ping"]) });
  assert.match(lines(unknownOp), /операции nope нет в contract\/operations\.json среза beta/);
  const noOwner = makeFixture(t, { "workspace/features/alpha/api.rs": callRs('"workspace/ghost"', '"ping"') });
  assert.match(lines(noOwner), /вызов операции у несуществующего владельца workspace\/ghost/);
  const viaConst = makeFixture(t, {
    "workspace/features/alpha/api.rs": `const BETA: &str = "workspace/beta";\n${callRs("BETA", '"nope"')}`, "workspace/features/beta/contract/operations.json": OPS(["ping"]),
  });
  assert.match(lines(viaConst), /операции nope нет в contract\/operations\.json среза beta/);
  const unresolved = makeFixture(t, { "workspace/features/alpha/api.rs": callRs("OWNER_FROM_ELSEWHERE", '"ping"') });
  assert.match(lines(unresolved), /владелец операции OWNER_FROM_ELSEWHERE не задан строкой в этом файле/);
});

// A call is recognised by the RESOLVED path of its callee (the use trees of the file: aliases, groups, `self as`, the full path), not by
// the shape of its tokens: no way of writing the call hides the edge.
test("operation calls: the call is found by its resolved path, however it is written", (t) => {
  const beta = { "workspace/features/beta/api.rs": callRs('"workspace/alpha"', '"pong"'), "workspace/features/beta/contract/operations.json": OPS(["ping"]), "workspace/features/alpha/contract/operations.json": OPS(["pong"]) };
  const body = (head, call) => `${head}\npub(super) fn router() {}\nfn go() { let _ = ${call}; }\n`;
  for (const [what, file] of [
    ["use …::call; call(…)", body("use app_platform::operations::call;", 'call("workspace/beta", &p, "ping", i)')],
    ["use …::call as c; c(…)", body("use app_platform::operations::call as c;", 'c("workspace/beta", &p, "ping", i)')],
    ["use …::{self as o}; o::call(…)", body("use app_platform::operations::{self as o};", 'o::call("workspace/beta", &p, "ping", i)')],
    ["use app_platform::{operations::{self as o}}", body("use app_platform::{operations::{self as o}};", 'o::call("workspace/beta", &p, "ping", i)')],
    ["use …::operations; operations::call(…)", body("use app_platform::operations;", 'operations::call("workspace/beta", &p, "ping", i)')],
    ["the glob use …::*; call(…)", body("use app_platform::operations::*;", 'call("workspace/beta", &p, "ping", i)')],
    ["the full path ::app_platform::operations::call(…)", body("", '::app_platform::operations::call("workspace/beta", &p, "ping", i)')],
  ]) {
    const root = makeFixture(t, { ...beta, "workspace/features/alpha/api.rs": file });
    assert.match(lines(root), /цикл срезов \(публичные входы и вызовы операций\): alpha → beta → alpha/, what);
  }
});

test("operation calls: the value of call without a call, and a call with arguments that cannot be read, are refused", (t) => {
  const value = makeFixture(t, { "workspace/features/alpha/api.rs": "use app_platform::operations::call;\npub(super) fn router() {}\nfn go() { let f = call; let _ = f; }\n" });
  assert.match(lines(value), /значение вызова операции без вызова/);
  const short = makeFixture(t, { "workspace/features/alpha/api.rs": 'use app_platform::operations::call;\npub(super) fn router() {}\nfn go() { let _ = call("workspace/beta"); }\n' });
  assert.match(lines(short), /вызов операции не разобран/);
});

test("host server Rust code cannot bypass build.rs with #[path] or include*! into src/slices; tests and cli are exempt", (t) => {
  const root = makeFixture(t, {});
  const hostMain = join(root, "src/app/server/src/main.rs");
  mkdirSync(dirname(hostMain), { recursive: true });
  writeFileSync(hostMain, 'fn main() {}\n#[cfg(test)]\nmod tests { #[path = "../../../slices/alpha/logic/api.rs"] mod a; }\n');
  const cliMain = join(root, "src/app/cli/main.rs");
  mkdirSync(dirname(cliMain), { recursive: true });
  writeFileSync(cliMain, '#[path = "../../slices/alpha/logic/api.rs"] mod a;\nfn main() {}\n');
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));

  writeFileSync(hostMain, '#[path = "../../../slices/alpha/logic/api.rs"]\nmod alpha;\nfn main() {}\n');
  assert.match(lines(root), /src\/app\/server\/src\/main\.rs:1: хост сервера обходит build\.rs через #\[path\]/);

  writeFileSync(hostMain, 'const RAW: &str = include_str!("../../../slices/alpha/logic/api.rs");\nfn main() { let _ = RAW; }\n');
  assert.match(lines(root), /src\/app\/server\/src\/main\.rs:1: хост сервера обходит build\.rs через include_str!/);

  writeFileSync(hostMain, 'const RAW: &str = include_str!["../../../slices/alpha/logic/api.rs"];\nfn main() { let _ = RAW; }\n');
  assert.match(lines(root), /src\/app\/server\/src\/main\.rs:1: хост сервера обходит build\.rs через include_str!/);

  writeFileSync(hostMain, 'const RAW: &[u8] = include_bytes!{"../../../slices/alpha/logic/api.rs"};\nfn main() { let _ = RAW; }\n');
  assert.match(lines(root), /src\/app\/server\/src\/main\.rs:1: хост сервера обходит build\.rs через include_bytes!/);

  writeFileSync(hostMain, '#[cfg(any(test, unix))]\n#[path = "../../../slices/alpha/logic/api.rs"]\nmod bad;\nfn main() {}\n');
  assert.match(lines(root), /src\/app\/server\/src\/main\.rs:2: хост сервера обходит build\.rs через #\[path\]/);

  writeFileSync(hostMain, '#[cfg(all(test, unix))]\nmod tests { #[path = "../../../slices/alpha/logic/api.rs"] mod a; }\nfn main() {}\n');
  assert.doesNotThrow(() => validateBoundaries(["all"], { root }));
});
