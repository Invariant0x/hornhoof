import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { canonErrors, validateMerged } from "./canon.mjs";
import { assertBundleIsolation, assertRoutesIsolation } from "./configurations.mjs";
import { updateLock } from "./contracts.mjs";
import { writeMemo } from "./memo.mjs";
import { auditQuality } from "./quality.mjs";
import { buildRelease } from "./release.mjs";

// Captain's control-accuracy suite: for every mandatory rule, prove the minimal triple:
//   1. valid code passes with 0 errors;
//   2. exactly one intentional violation is rejected by the expected rule naming file + reason;
//   3. after fixing that violation, the exact same tree passes with 0 errors again.
// Uses the existing validators directly without duplicating any rule logic.

const REPO_ROOT = fileURLToPath(new URL("..", import.meta.url));
const RULE_VERSION = readFileSync(join(REPO_ROOT, "standard/VERSION"), "utf8").trim();

function writeFiles(root, map) {
  for (const [rel, content] of Object.entries(map)) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function unlock(dir) {
  if (!existsSync(dir)) return;
  try { chmodSync(dir, 0o755); } catch { /* best-effort */ }
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    try {
      const st = lstatSync(p);
      if (st.isSymbolicLink()) continue;
      if (st.isDirectory()) unlock(p);
      else chmodSync(p, 0o644);
    } catch { /* best-effort */ }
  }
}

function makeValidRepo(dir) {
  writeFiles(dir, {
    "project.json": JSON.stringify({
      project_id: "p-ctrl-1a2b3c",
      title: "Control Fixture",
      owner: "captain",
      kind: "web-server",
      targets: ["web", "server"],
      canon: { version: RULE_VERSION, release_id: `${RULE_VERSION}-000000000000` },
    }, null, 2) + "\n",
    "AGENTS.md": "# Agents\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "ARCHITECTURE.md": "# Architecture\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "README.md": "# Control Fixture\nOverview.\n",
    "Cargo.toml": '[workspace]\nmembers = ["src/platform/core", "src/app/server"]\nresolver = "2"\n',
    "Cargo.lock": "# lock\n",
    ".gitignore": "target/\nnode_modules/\ndist/\n",
    ".dockerignore": "target/\nnode_modules/\ndist/\n",
    "package.json": JSON.stringify({
      name: "control-fixture",
      private: true,
      type: "module",
      dependencies: { react: "^19" },
      devDependencies: { typescript: "^5" },
    }, null, 2) + "\n",
    "package-lock.json": '{"name":"control-fixture","lockfileVersion":3}\n',
    "tsconfig.json": JSON.stringify({
      compilerOptions: { paths: { "@contract": ["./src/platform/web/contract.ts"] } },
    }, null, 2) + "\n",
    "decisions/README.md": "# Decisions\nRecords.\n",
    "stack/vite.config.mjs": "export default {};\n",
    "standard/README.md": "# Standard\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "decisions/contracts.lock.json": JSON.stringify({ version: 1, contracts: {} }, null, 2) + "\n",
    "standard/frozen.json": JSON.stringify({ version: 1, entries: [] }, null, 2) + "\n",
    "src/platform/core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\nedition = "2024"\n',
    "src/platform/core/src/lib.rs": "pub fn ready() -> bool { true }\n",
    "src/platform/web/contract.ts": "export interface Feature { id: string; }\n",
    "src/app/server/Cargo.toml": '[package]\nname = "app-server"\nversion = "0.1.0"\nedition = "2024"\n',
    "src/app/server/src/main.rs": "fn main() {}\n",
    "src/app/web/app.tsx": 'import A from "../../slices/shared/alpha/ui/web/view";\nexport const App = A;\n',
    "src/slices/shared/alpha/feature.json": JSON.stringify({ id: "shared/alpha", title: "Alpha", acceptance: ["Alpha works."] }, null, 2) + "\n",
    "src/slices/shared/alpha/contract/api.ts": "export interface AlphaItem { id: string; note?: string; }\n",
    "src/slices/shared/alpha/logic/api.rs": "pub(super) fn router() -> bool { true }\n",
    "src/slices/shared/alpha/ui/web/Internal.tsx": "export const SECRET = 42;\n",
    "src/slices/shared/alpha/ui/web/view.tsx": 'import { SECRET } from "./Internal";\nexport default function AlphaView() { return SECRET; }\n',
    "src/slices/shared/alpha/tests/view.test.tsx": "export const ok = true;\n",
    "src/slices/shared/beta/feature.json": JSON.stringify({ id: "shared/beta", title: "Beta", acceptance: ["Beta works."] }, null, 2) + "\n",
    "src/slices/shared/beta/logic/api.rs": "pub(super) fn router() -> bool { true }\n",
    "src/slices/shared/beta/ui/web/view.tsx": "export default function BetaView() { return 1; }\n",
    "src/slices/shared/beta/tests/view.test.tsx": "export const ok = true;\n",
  });
  writeMemo({ root: dir });
  updateLock(dir);
}

function checkTree(dir) {
  const errs = [...canonErrors({ root: dir })];
  try {
    validateBoundaries(["all"], { root: dir });
  } catch (err) {
    errs.push(...String(err.message).split("\n").filter(Boolean));
  }
  return errs;
}

function assertRoundTrip(t, id, expectedPattern, mutate, fix) {
  const dir = mkdtempSync(join(tmpdir(), `ctrl-${id}-`));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  makeValidRepo(dir);
  assert.deepEqual(checkTree(dir), [], `${id}: baseline must pass with 0 errors`);
  mutate(dir);
  const violated = checkTree(dir);
  assert.ok(
    violated.some((msg) => expectedPattern.test(msg)),
    `${id}: expected violation matching ${expectedPattern}, got:\n${violated.join("\n")}`,
  );
  fix(dir);
  assert.deepEqual(checkTree(dir), [], `${id}: fixed tree must pass with 0 errors`);
}

test("round-trip minimal pairs for tree, boundaries, ownership, contracts, platform and self-canon rules", (t) => {
  assertRoundTrip(t, "wrong-root", /helpers: не входит в перечень корня/,
    (d) => writeFiles(d, { "helpers/bad.ts": "export const x = 1;\n" }),
    (d) => rmSync(join(d, "helpers"), { recursive: true, force: true }));

  assertRoundTrip(t, "decisions-code", /decisions\/evil\.ts:.*decisions\//,
    (d) => writeFiles(d, { "decisions/evil.ts": "export const x = 1;\n" }),
    (d) => rmSync(join(d, "decisions/evil.ts")));

  assertRoundTrip(t, "secrets-env", /src\/slices\/shared\/alpha\/logic\/\.env/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/.env": "SECRET=1\n" }),
    (d) => rmSync(join(d, "src/slices/shared/alpha/logic/.env")));

  assertRoundTrip(t, "symlink-escape", /src\/app\/web\/leak\.tsx: симлинк запрещён/,
    (d) => symlinkSync("../../slices/shared/alpha/ui/web/Internal.tsx", join(d, "src/app/web/leak.tsx")),
    (d) => rmSync(join(d, "src/app/web/leak.tsx")));

  assertRoundTrip(t, "ts-cross-slice", /импорт внутренностей чужого среза shared\/alpha/,
    (d) => writeFiles(d, { "src/slices/shared/beta/ui/web/view.tsx": 'import { SECRET } from "../../../alpha/ui/web/Internal";\nexport default function BetaView() { return SECRET; }\n' }),
    (d) => writeFiles(d, { "src/slices/shared/beta/ui/web/view.tsx": "export default function BetaView() { return 1; }\n" }));

  assertRoundTrip(t, "rust-super-grouped", /super::super:: выходит за модуль среза/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": "use super::{super::frontend};\npub(super) fn router() -> bool { true }\n" }),
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": "pub(super) fn router() -> bool { true }\n" }));

  assertRoundTrip(t, "rust-app-platform-alias", /app_platform/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": "use app_platform::{self as p};\npub(super) fn router() -> bool { let _ = p::catalog::get(); true }\n" }),
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": "pub(super) fn router() -> bool { true }\n" }));

  assertRoundTrip(t, "ownership-raw-ident", /запись в чужой ключ shared\/beta/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": 'pub(super) fn router() -> bool { app_platform::documents::r#commit_as("shared/beta", 1); true }\n' }),
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": "pub(super) fn router() -> bool { true }\n" }));

  assertRoundTrip(t, "ownership-store-method-foreign", /запись в чужой или служебный путь state\/beta\.json/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": 'pub(super) fn router() -> bool { let s = store.for_slice("shared/alpha").unwrap(); let _ = s.write_json("state/beta.json", &1); true }\n' }),
    (d) => writeFiles(d, { "src/slices/shared/alpha/logic/api.rs": 'pub(super) fn router() -> bool { let s = store.for_slice("shared/alpha").unwrap(); let _ = s.write_json("state/alpha.json", &1); true }\n' }));

  assertRoundTrip(t, "contract-type-change", /у AlphaItem поле id сменило тип: было string, стало number/,
    (d) => writeFiles(d, { "src/slices/shared/alpha/contract/api.ts": "export interface AlphaItem { id: number; note?: string; }\n" }),
    (d) => writeFiles(d, { "src/slices/shared/alpha/contract/api.ts": "export interface AlphaItem { id: string; note?: string; }\n" }));

  assertRoundTrip(t, "platform-slice-name", /src\/platform\/core\/src\/lib\.rs:1: платформа называет срез shared\/alpha/,
    (d) => writeFiles(d, { "src/platform/core/src/lib.rs": 'pub const LEAK: &str = "shared/alpha";\npub fn ready() -> bool { true }\n' }),
    (d) => writeFiles(d, { "src/platform/core/src/lib.rs": "pub fn ready() -> bool { true }\n" }));

  // Self-canon: standard/ itself and host src/app/web are subject to the same canon without exemptions.
  assertRoundTrip(t, "self-standard-import", /standard\/leak\.mjs: инструмент контроля standard\/ не может импортировать код продукта/,
    (d) => writeFiles(d, { "standard/leak.mjs": 'import { SECRET } from "../src/slices/shared/alpha/ui/web/Internal.tsx";\nexport const v = SECRET;\n' }),
    (d) => rmSync(join(d, "standard/leak.mjs")));

  assertRoundTrip(t, "self-standard-abs-and-file-url", /standard\/abs\.mjs: импорт standard\/ выходит за пределы репозитория/,
    (d) => writeFiles(d, { "standard/abs.mjs": 'import x from "file:///etc/passwd";\nexport const v = x;\n' }),
    (d) => rmSync(join(d, "standard/abs.mjs")));

  assertRoundTrip(t, "self-standard-malformed-file-url", /standard\/badurl\.mjs: некорректный file:\/\/ импорт в standard\/ запрещён/,
    (d) => writeFiles(d, { "standard/badurl.mjs": 'import x from "file://bad%ZZ/path";\nexport const v = x;\n' }),
    (d) => rmSync(join(d, "standard/badurl.mjs")));

  assertRoundTrip(t, "self-standard-domain", /standard\/domain\.mjs:1: инструмент контроля standard\/ называет срез directions\/ship\/flight/,
    (d) => writeFiles(d, { "standard/domain.mjs": 'export const BAD = "directions/ship/flight";\n' }),
    (d) => rmSync(join(d, "standard/domain.mjs")));

  assertRoundTrip(t, "self-host-internal", /src\/app\/web\/app\.tsx: хост импортирует внутренний модуль среза shared\/alpha/,
    (d) => writeFiles(d, { "src/app/web/app.tsx": 'import { SECRET } from "../../slices/shared/alpha/ui/web/Internal";\nexport const App = SECRET;\n' }),
    (d) => writeFiles(d, { "src/app/web/app.tsx": 'import A from "../../slices/shared/alpha/ui/web/view";\nexport const App = A;\n' }));

  assertRoundTrip(t, "self-host-rust-include", /src\/app\/server\/src\/main\.rs:1: хост сервера обходит build\.rs через include_str!/,
    (d) => writeFiles(d, { "src/app/server/src/main.rs": 'const LEAK: &str = include_str!["../../../slices/shared/alpha/logic/api.rs"];\nfn main() { let _ = LEAK; }\n' }),
    (d) => writeFiles(d, { "src/app/server/src/main.rs": "fn main() {}\n" }));
});

test("fail-closed: missing oxlint or rustfmt cannot produce PASS", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ctrl-failclosed-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  makeValidRepo(dir);
  writeFiles(dir, { "package.json": JSON.stringify({ name: "ctrl", private: true, type: "module" }) + "\n" });
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: dir, encoding: "utf8" });
  git("init", "-q");
  git("add", "-A");
  git("commit", "-q", "-m", "base");
  const base = git("rev-parse", "HEAD").trim();

  writeFiles(dir, { "src/slices/shared/alpha/ui/web/Internal.tsx": "export const SECRET = 99;\n" });
  const lintReport = auditQuality({ root: dir, base, runLint: true, runFmt: false, runPackageAudit: false });
  assert.equal(lintReport.ok, false, "missing oxlint must fail closed");
  assert.ok(lintReport.errors.some((e) => e.kind === "lint" && /fail-closed/.test(e.message)));

  writeFiles(dir, { "src/slices/shared/alpha/logic/api.rs": "pub(super) fn router() -> bool { false }\n" });
  const prevPath = process.env.PATH ?? "";
  const pathWithoutRustfmt = prevPath.split(":").filter((p) => p && !existsSync(join(p, "rustfmt"))).join(":");
  process.env.PATH = pathWithoutRustfmt;
  try {
    const fmtReport = auditQuality({ root: dir, base, runLint: false, runFmt: true, runPackageAudit: false });
    assert.equal(fmtReport.ok, false, "missing rustfmt must fail closed");
    assert.ok(fmtReport.errors.some((e) => e.kind === "format" && /fail-closed/.test(e.message)));
  } finally {
    process.env.PATH = prevPath;
  }
});

test("anti-sabotage: symlinked launcher path refuses broken project and project_id/stage cannot traverse evidence/", (t) => {
  const scratch = mkdtempSync(join(tmpdir(), "ctrl-m03-"));
  const realScratch = realpathSync(scratch);
  t.after(() => {
    unlock(realScratch);
    rmSync(realScratch, { recursive: true, force: true });
  });

  const sysReal = join(realScratch, "system");
  const built = buildRelease({ sourceRoot: REPO_ROOT, systemDir: sysReal, toolchain: join(REPO_ROOT, "node_modules") });

  // Create an explicit symlink to the system folder to exercise symlinked launcher invocation on all OSes.
  const sysLink = join(realScratch, "sys-link");
  symlinkSync(sysReal, sysLink);

  const broken = join(realScratch, "broken");
  mkdirSync(broken, { recursive: true });
  writeFileSync(join(broken, "project.json"), "{ invalid");
  const runSym = spawnSync(process.execPath, [join(sysLink, "bin/canon-check.mjs"), broken, "--stage", "feature", "--system", sysReal], { encoding: "utf8" });
  assert.equal(runSym.status, 2, `symlinked launcher must refuse broken project, got status=${runSym.status}`);
  assert.match(runSym.stderr, /project\.json не читается/);

  // Untrusted project_id path traversal must be refused without writing outside <system>/evidence/.
  const evil = join(realScratch, "evil");
  mkdirSync(evil, { recursive: true });
  writeFileSync(join(evil, "project.json"), JSON.stringify({
    project_id: "../canon/declines",
    title: "Evil",
    owner: "attacker",
    kind: "no-code",
    canon: { version: built.version, release_id: built.release_id },
  }));
  const runEvil = spawnSync(process.execPath, [join(sysReal, "bin/canon-check.mjs"), evil, "--stage", "feature", "--trial", "--system", sysReal], { encoding: "utf8" });
  assert.equal(runEvil.status, 2);
  assert.equal(existsSync(join(sysReal, "canon/declines")), false, "traversal must not create canon/declines");

  // Untrusted --stage traversal must also be refused without writing a file.
  const good = join(realScratch, "good");
  mkdirSync(good, { recursive: true });
  writeFileSync(join(good, "project.json"), JSON.stringify({
    project_id: "p-good-123456",
    title: "Good",
    owner: "owner",
    kind: "no-code",
    canon: { version: built.version, release_id: built.release_id },
  }));
  const runStageEvil = spawnSync(process.execPath, [join(sysReal, "bin/canon-check.mjs"), good, "--stage", "../../escape", "--trial", "--system", sysReal], { encoding: "utf8" });
  assert.equal(runStageEvil.status, 2);
  assert.equal(existsSync(join(sysReal, "evidence/p-good-123456")), false, "invalid stage must not write evidence");
});

test("merged branches: two independently valid branches fail when merged with conflicting slice id", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ctrl-merge-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  makeValidRepo(dir);
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: dir, encoding: "utf8" });
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "-m", "base");

  git("checkout", "-q", "-b", "branch-a");
  writeFiles(dir, {
    "src/slices/shared/gamma/feature.json": JSON.stringify({ id: "shared/gamma", title: "Gamma", acceptance: ["ok"] }) + "\n",
    "src/slices/shared/gamma/logic/api.rs": "pub(super) fn router() -> bool { true }\n",
    "src/slices/shared/gamma/ui/web/view.tsx": "export default function G() { return 1; }\n",
    "src/slices/shared/gamma/tests/view.test.tsx": "export const ok = true;\n",
  });
  git("add", "-A");
  git("commit", "-q", "-m", "a");
  assert.deepEqual(checkTree(dir), []);

  git("checkout", "-q", "-b", "branch-b", "main");
  writeFiles(dir, {
    "src/slices/shared/gamma-dup/feature.json": JSON.stringify({ id: "shared/gamma", title: "Gamma Dup", acceptance: ["ok"] }) + "\n",
    "src/slices/shared/gamma-dup/logic/api.rs": "pub(super) fn router() -> bool { true }\n",
    "src/slices/shared/gamma-dup/ui/web/view.tsx": "export default function G2() { return 2; }\n",
    "src/slices/shared/gamma-dup/tests/view.test.tsx": "export const ok = true;\n",
  });
  git("add", "-A");
  git("commit", "-q", "-m", "b");

  assert.throws(() => validateMerged("branch-a", { root: dir }), /уже занят|имя папки/);
});

test("configuration isolation negative controls run in fast tool suite (NEW-2)", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ctrl-cfg-iso-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  makeValidRepo(dir);

  const cleanRoutes = 'mod shared_in_alpha { const ID: &str = "shared/alpha"; }\n';
  assert.doesNotThrow(() => assertRoutesIsolation(cleanRoutes, ["shared/alpha"], ["shared/beta"]));
  assert.throws(
    () => assertRoutesIsolation(`${cleanRoutes}mod shared_in_beta {}\n`, ["shared/alpha"], ["shared/beta"]),
    /исключённый срез|beta/i,
  );
  const manifest = { "src/slices/shared/alpha/ui/web/view.tsx": { file: "assets/alpha.js" } };
  const cleanBundle = [{ rel: "assets/alpha.js", content: "console.log('alpha');\n" }];
  assert.doesNotThrow(() => assertBundleIsolation(manifest, cleanBundle, ["shared/alpha"], ["shared/beta"], ["THREE_LEAK"], [], dir));
  const leakedBundle = [{ rel: "assets/alpha.js", content: "const x = 'THREE_LEAK';\n" }];
  assert.throws(
    () => assertBundleIsolation(manifest, leakedBundle, ["shared/alpha"], ["shared/beta"], ["THREE_LEAK"], [], dir),
    /THREE_LEAK/,
  );
});
