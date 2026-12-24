import { PROJECT_FILE, sliceLayout } from "./canon/rules.mjs";
import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, posix, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { validateBoundaries } from "./boundaries.mjs";
import { vitestArgs } from "./cycle.mjs";
import { assertPackagesClean } from "./packages.mjs";
import { directory, discover, hasView, viewModule } from "./slices.mjs";

const REPO_ROOT = fileURLToPath(new URL("..", import.meta.url));

function makeSyntheticSlice({ id, title, marker, endpointField, acceptance, screen = true }) {
  const safeIdent = id.replace(/[^a-zA-Z0-9]+/g, "_");
  const base = {
    "feature.json": JSON.stringify({ id, title, acceptance, screen }, null, 2) + "\n",
    "logic/api.rs": [
      "use axum::{Json, Router, routing::get};",
      "use serde::Serialize;",
      "",
      "#[derive(Serialize)]",
      "struct Status {",
      "    ready: bool,",
      `    ${endpointField}: &'static str,`,
      "}",
      "",
      "pub(super) fn router() -> Router {",
      `    Router::new().route("/", get(|| async { Json(Status { ready: true, ${endpointField}: "${marker}" }) }))`,
      "}",
      "",
      "#[cfg(test)]",
      '#[path = "../tests/api.rs"]',
      "mod tests;",
      "",
    ].join("\n"),
    "tests/api.rs": [
      "    use super::*;",
      "    use axum::{body::{Body, to_bytes}, http::Request};",
      "    use tower::ServiceExt;",
      "",
      "    #[tokio::test]",
      `    async fn ${safeIdent}_endpoint_is_isolated() {`,
      '        let req = Request::get("/").body(Body::empty()).unwrap();',
      "        let res = router().oneshot(req).await.unwrap();",
      "        assert_eq!(res.status(), 200);",
      "        let bytes = to_bytes(res.into_body(), 4096).await.unwrap();",
      "        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();",
      '        assert_eq!(value["ready"], true);',
      `        assert_eq!(value[${JSON.stringify(endpointField)}], ${JSON.stringify(marker)});`,
      "    }",
      "",
    ].map((line) => line.slice(4)).join("\n"),
  };
  if (!screen) return base;
  return {
    ...base,
    "ui/web/view.module.css": [
      ".surface {",
      "  display: grid;",
      "  gap: 8px;",
      "  padding: 12px;",
      "}",
      "",
    ].join("\n"),
    "ui/web/view.tsx": [
      'import type { Feature } from "@contract";',
      'import styles from "./view.module.css";',
      "",
      `export const SLICE_MARKER = ${JSON.stringify(marker)};`,
      "",
      "export function describeStatus(data: unknown): string {",
      `  if (data && typeof data === "object" && "ready" in data && data.ready === true) return ${JSON.stringify(title)};`,
      '  throw new Error("Invalid status");',
      "}",
      "",
      "export default function View({ title }: Feature) {",
      "  return (",
      `    <section className={styles.surface} data-slice-marker={SLICE_MARKER}>`,
      "      <h2>{title}</h2>",
      `      <p>${marker}</p>`,
      "    </section>",
      "  );",
      "}",
      "",
    ].join("\n"),
    "tests/view.test.tsx": [
      'import { expect, test } from "vitest";',
      'import { describeStatus, SLICE_MARKER } from "../ui/web/view";',
      "",
      `test(${JSON.stringify(`${id} view contract`)}, () => {`,
      `  expect(SLICE_MARKER).toBe(${JSON.stringify(marker)});`,
      `  expect(describeStatus({ ready: true })).toBe(${JSON.stringify(title)});`,
      "  expect(() => describeStatus({ ready: false })).toThrow();",
      "});",
      "",
    ].join("\n"),
  };
}

const syntheticId = (...parts) => parts.join("/");
const scopes = sliceLayout();
const SYNTHETIC_BACKGROUND_ID = syntheticId(scopes.common, "background-check");
const SYNTHETIC_OPTIONAL_ID = syntheticId(scopes.common, "optional-module");
const SYNTHETIC_ALT_DIRECTION_ID = syntheticId(scopes.directions, "alt", "space");
const SYNTHETIC_MINIMAL_ID = syntheticId(scopes.directions, "minimal", "surface");
const SYNTHETIC_BROKEN_ID = syntheticId(scopes.directions, "excluded", "broken");

function sliceSourceText(repoRoot, id) {
  const dir = join(repoRoot, directory(id, repoRoot));
  return walkFiles(dir)
    .filter((f) => /\.(?:[cm]?[tj]sx?|rs|css)$/.test(f))
    .map((f) => readFileSync(f, "utf8"))
    .join("\n");
}

function sliceHasCrossSliceRef(text) {
  return /\.\.\/\.\.\/(?:[a-z0-9-]+\/(?:ui|contract)|slices\/)/.test(text)
    || /\.\.\/\.\.\/\.\.\/[a-z0-9-]+\/(?:ui|contract)/.test(text)
    || /operations::call\(/.test(text);
}

// Dynamically builds four universal, domain-agnostic independence configurations from whatever
// slices exist in the repository — zero hardcoded domain or slice names inside standard/.
export function buildReferenceConfigurations(repoRoot = REPO_ROOT) {
  const absRoot = resolve(repoRoot);
  const repoSlices = discover(absRoot);
  const sharedPrefix = syntheticId(scopes.common, "");
  const directionPrefix = syntheticId(scopes.directions, "");
  const meta = repoSlices.map((id) => {
    const text = sliceSourceText(absRoot, id);
    return {
      id,
      dir: directory(id, absRoot),
      isShared: id.startsWith(sharedPrefix),
      isDirection: id.startsWith(directionPrefix),
      directionName: id.startsWith(directionPrefix) ? id.split("/")[1] : null,
      usesThree: /\bfrom\s+["']three["']|\bimport\s+["']three["']/.test(text),
      usesXterm: /@xterm\/xterm/.test(text),
      standalone: !sliceHasCrossSliceRef(text),
    };
  });

  const standaloneShared = meta.filter((m) => m.isShared && m.standalone && !m.usesThree && !m.usesXterm);
  const primaryDirection = meta.find((m) => m.isDirection && m.usesThree)?.directionName ?? meta.find((m) => m.isDirection)?.directionName ?? null;
  const primaryDirectionSlices = primaryDirection
    ? meta.filter((m) => m.directionName === primaryDirection && m.standalone)
    : [];
  const allDirectionDirs = meta.filter((m) => m.isDirection).map((m) => m.dir);

  const sharedA = standaloneShared.slice(0, 5).map((m) => m.id);
  const sharedB = standaloneShared.slice(0, 6).map((m) => m.id);
  const sharedAlt = standaloneShared.slice(2, 7).map((m) => m.id);
  const directionPick = [
    ...primaryDirectionSlices.filter((m) => m.usesThree).slice(0, 1),
    ...primaryDirectionSlices.filter((m) => !m.usesThree).slice(0, 2),
  ].map((m) => m.id);

  return Object.freeze([
    Object.freeze({
      name: "single-direction",
      label: "Одно направление",
      description: "Общие сценарии с одним подключённым направлением.",
      included: Object.freeze([...sharedA, ...directionPick]),
      synthetic: Object.freeze({}),
      excludedSyntheticSlices: Object.freeze([SYNTHETIC_OPTIONAL_ID, SYNTHETIC_ALT_DIRECTION_ID, SYNTHETIC_MINIMAL_ID]),
      requiredBundleMarkers: Object.freeze([]),
      excludedBundleMarkers: Object.freeze([
        "ALT_DIRECTION_SPACE_MARKER",
        "OPTIONAL_MODULE_SLICE_MARKER",
        "MINIMAL_SURFACE_DIRECTION_MARKER",
        "xterm",
      ]),
    }),
    Object.freeze({
      name: "shared-only",
      label: "Только общие сценарии",
      description: "Сборка shared без направлений, 3D-сцены и Three.js.",
      included: Object.freeze(sharedB),
      synthetic: Object.freeze({}),
      excludedSyntheticSlices: Object.freeze([SYNTHETIC_OPTIONAL_ID, SYNTHETIC_ALT_DIRECTION_ID, SYNTHETIC_MINIMAL_ID]),
      requiredBundleMarkers: Object.freeze([]),
      excludedBundleMarkers: Object.freeze([
        "WebGLRenderer",
        ...allDirectionDirs,
        "BACKGROUND_API_ONLY_MARKER",
        "xterm",
        "ALT_DIRECTION_SPACE_MARKER",
        "OPTIONAL_MODULE_SLICE_MARKER",
        "MINIMAL_SURFACE_DIRECTION_MARKER",
      ]),
    }),
    Object.freeze({
      name: "optional-modules",
      label: "Разные необязательные модули",
      description: "Общие сценарии с дополнительными модулями и независимым направлением без Three.js.",
      included: Object.freeze([...sharedAlt, SYNTHETIC_BACKGROUND_ID, SYNTHETIC_OPTIONAL_ID, SYNTHETIC_ALT_DIRECTION_ID]),
      synthetic: Object.freeze({
        [SYNTHETIC_BACKGROUND_ID]: makeSyntheticSlice({
          id: SYNTHETIC_BACKGROUND_ID,
          title: "Background check",
          marker: "BACKGROUND_API_ONLY_MARKER",
          endpointField: "background",
          acceptance: ["Маршрут доступен на сервере и не создаёт страницу в клиенте."],
          screen: false,
        }),
        [SYNTHETIC_OPTIONAL_ID]: makeSyntheticSlice({
          id: SYNTHETIC_OPTIONAL_ID,
          title: "Optional Module",
          marker: "OPTIONAL_MODULE_SLICE_MARKER",
          endpointField: "module",
          acceptance: ["Подключаемый модуль рабочего пространства работает независимо от остальных необязательных срезов."],
        }),
        [SYNTHETIC_ALT_DIRECTION_ID]: makeSyntheticSlice({
          id: SYNTHETIC_ALT_DIRECTION_ID,
          title: "Alternate Space",
          marker: "ALT_DIRECTION_SPACE_MARKER",
          endpointField: "space",
          acceptance: ["Независимое направление подключается и собирается без других направлений и 3D-зависимостей."],
        }),
      }),
      excludedSyntheticSlices: Object.freeze([SYNTHETIC_MINIMAL_ID]),
      requiredBundleMarkers: Object.freeze(["OPTIONAL_MODULE_SLICE_MARKER", "ALT_DIRECTION_SPACE_MARKER"]),
      excludedBundleMarkers: Object.freeze([
        "WebGLRenderer",
        ...allDirectionDirs,
        "BACKGROUND_API_ONLY_MARKER",
        "xterm",
        "MINIMAL_SURFACE_DIRECTION_MARKER",
      ]),
    }),
    Object.freeze({
      name: "minimal",
      label: "Минимум",
      description: "Минимальная независимая конфигурация с одним базовым срезом без необязательных модулей рабочего пространства и без Three.js.",
      included: Object.freeze([SYNTHETIC_MINIMAL_ID]),
      synthetic: Object.freeze({
        [SYNTHETIC_MINIMAL_ID]: makeSyntheticSlice({
          id: SYNTHETIC_MINIMAL_ID,
          title: "Minimal Surface",
          marker: "MINIMAL_SURFACE_DIRECTION_MARKER",
          endpointField: "surface",
          acceptance: ["Минимальная конфигурация собирается и проходит проверки без необязательных модулей и других направлений."],
        }),
      }),
      excludedSyntheticSlices: Object.freeze([SYNTHETIC_OPTIONAL_ID, SYNTHETIC_ALT_DIRECTION_ID]),
      requiredBundleMarkers: Object.freeze(["MINIMAL_SURFACE_DIRECTION_MARKER"]),
      excludedBundleMarkers: Object.freeze([
        "WebGLRenderer",
        ...allDirectionDirs,
        "BACKGROUND_API_ONLY_MARKER",
        "xterm",
        "ALT_DIRECTION_SPACE_MARKER",
        "OPTIONAL_MODULE_SLICE_MARKER",
      ]),
    }),
  ]);
}

export const REFERENCE_CONFIGURATIONS = buildReferenceConfigurations(REPO_ROOT);

export function rustModuleName(id) {
  return id.replaceAll("/", "_in_").replaceAll("-", "_dash_");
}

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(files)) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function walkFiles(dir) {
  const out = [];
  if (!existsSync(dir)) return out;
  const visit = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = join(current, entry.name);
      if (entry.isDirectory()) visit(full);
      else if (entry.isFile()) out.push(full);
    }
  };
  visit(dir);
  return out;
}

// A stage whose step failed stays on disk for the reader (its path is in the message); the others are removed.
const keptStages = new Set();
export function dropStage(stageDir) {
  if (!keptStages.has(stageDir)) rmSync(stageDir, { recursive: true, force: true });
}

const MAX_SHOWN_ERRORS = 10;

/** The text of a failed step: the rendered compiler errors of a `--message-format=json` stream (errors only, the first ten), else the tail of the output. */
function failureDetail(output) {
  const errors = [];
  for (const line of output.split("\n")) {
    if (!line.startsWith("{")) continue;
    try {
      const { reason, message } = JSON.parse(line);
      if (reason === "compiler-message" && message?.level === "error" && message.rendered) errors.push(message.rendered.trimEnd());
    } catch { /* not a message of the compiler */ }
  }
  if (!errors.length) return output.slice(-2000);
  const more = errors.length > MAX_SHOWN_ERRORS ? `\n… ещё ${errors.length - MAX_SHOWN_ERRORS} ошибок` : "";
  return `${errors.slice(0, MAX_SHOWN_ERRORS).join("\n\n")}${more}`;
}

export function runSync(command, args, { cwd, env, timeout = 120_000 }) {
  const res = spawnSync(command, args, {
    cwd,
    env,
    encoding: "utf8",
    timeout,
    maxBuffer: 32 * 1024 * 1024,
  });
  if (res.error) throw res.error;
  if (res.status !== 0) {
    const output = [res.stdout, res.stderr].filter(Boolean).join("\n");
    const full = join(cwd, ".failure-output.txt");
    writeFileSync(full, output);
    keptStages.add(cwd);
    throw new Error(`${command} ${args.join(" ")} failed (exit ${res.status}):\n${failureDetail(output)}\n\nполный вывод: ${full}`);
  }
  return res;
}

export function assertRoutesIsolation(routesText, included, excludedSlices) {
  const errors = [];
  for (const id of included) {
    const mod = rustModuleName(id);
    if (!routesText.includes(`mod ${mod} `) || !routesText.includes(JSON.stringify(id))) {
      errors.push(`routes.rs: отсутствует включённый срез ${id} (${mod})`);
    }
  }
  for (const id of excludedSlices) {
    const mod = rustModuleName(id);
    if (routesText.includes(mod) || routesText.includes(JSON.stringify(id))) {
      errors.push(`routes.rs: обнаружен исключённый срез ${id}`);
    }
  }
  if (errors.length) throw new Error(errors.join("\n"));
}

export function assertBundleIsolation(
  manifest,
  bundleFiles,
  included,
  excludedSlices,
  excludedMarkers,
  requiredMarkers = [],
  root = ".",
) {
  const errors = [];
  const manifestKeys = Object.keys(manifest);
  for (const id of included) {
    const expectedView = `${viewModule(id, root)}.tsx`;
    if (!hasView(id, root)) {
      if (manifestKeys.includes(expectedView)) errors.push(`vite manifest: экран серверного среза ${expectedView}`);
    } else if (!manifestKeys.includes(expectedView)) {
      errors.push(`vite manifest: отсутствует view включённого среза ${expectedView}`);
    }
  }
  for (const id of excludedSlices) {
    const excludedDir = `${directory(id, root)}/`;
    if (manifestKeys.some((k) => k.startsWith(excludedDir))) {
      errors.push(`vite manifest: обнаружен исключённый срез ${id}`);
    }
  }

  const textAssets = bundleFiles.filter((f) => /\.(?:js|mjs|css|html|json)$/i.test(f.rel));
  for (const marker of requiredMarkers) {
    if (!textAssets.some((file) => file.content.includes(marker))) {
      errors.push(`vite dist: отсутствует обязательный маркер включённого среза "${marker}"`);
    }
  }
  for (const marker of excludedMarkers) {
    for (const file of textAssets) {
      if (file.content.includes(marker)) {
        errors.push(`vite dist (${file.rel}): обнаружен маркер исключённого пакета или направления "${marker}"`);
        break;
      }
    }
    if (bundleFiles.some((f) => f.rel.includes(marker))) {
      errors.push(`vite dist: обнаружен файл исключённого ресурса "${marker}"`);
    }
  }
  if (errors.length) throw new Error(errors.join("\n"));
}

function createStageSkeleton(repoRoot) {
  const absRoot = resolve(repoRoot);
  mkdirSync(join(absRoot, "target"), { recursive: true });
  const stageDir = mkdtempSync(join(absRoot, "target", "p4-cfg-"));
  for (const file of [PROJECT_FILE, "Cargo.toml", "Cargo.lock", "package.json", "tsconfig.json"]) {
    cpSync(join(absRoot, file), join(stageDir, file));
  }
  mkdirSync(join(stageDir, "stack"), { recursive: true });
  cpSync(join(absRoot, "stack/vite.config.mjs"), join(stageDir, "stack/vite.config.mjs"));
  symlinkSync(join(absRoot, "node_modules"), join(stageDir, "node_modules"));

  const skipTarget = (src) => basename(src) !== "target";
  // Every crate of the Cargo workspace (a new platform crate comes along without a second list) and the web platform.
  const members = readFileSync(join(absRoot, "Cargo.toml"), "utf8").match(/^members\s*=\s*\[([^\]]*)\]/m)?.[1] ?? "";
  const crates = [...members.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  for (const dir of [...crates, "src/platform/web"]) {
    cpSync(join(absRoot, dir), join(stageDir, dir), { recursive: true, filter: skipTarget });
  }

  // A universal convention-based web entry: it loads whichever slice views the stage holds, with no slice named in it.
  mkdirSync(join(stageDir, "src/app/web"), { recursive: true });
  writeFileSync(
    join(stageDir, "src/app/web/index.html"),
    [
      "<!doctype html>",
      '<html lang="en">',
      '  <head><meta charset="utf-8"><title>Hornhoof</title></head>',
      "  <body>",
      '    <div id="root"></div>',
      '    <script type="module" src="/main.tsx"></script>',
      "  </body>",
      "</html>",
      "",
    ].join("\n"),
  );
  writeFileSync(
    join(stageDir, "src/app/web/main.tsx"),
    [
      "const views = import.meta.glob([",
      '  "../../slices/shared/*/ui/web/view.tsx",',
      '  "../../slices/directions/*/*/ui/web/view.tsx",',
      "]);",
      'const root = document.getElementById("root")!;',
      "for (const [path, load] of Object.entries(views)) {",
      '  void load().then((module) => { root.append(path + ":" + String((module as { default: unknown }).default)); });',
      "}",
      "",
    ].join("\n"),
  );
  return stageDir;
}

function populateStageSlices(stageDir, repoRoot, included, synthetic = {}, extraFiles = {}) {
  for (const dir of [scopes.root, "dist", ".p4-types"]) {
    rmSync(join(stageDir, dir), { recursive: true, force: true });
  }
  mkdirSync(join(stageDir, scopes.root), { recursive: true });
  // A configuration grants resources only to the owners installed with it.
  const grants = "src/app/server/resources.json";
  if (existsSync(join(repoRoot, grants))) {
    const source = JSON.parse(readFileSync(join(repoRoot, grants), "utf8"));
    const selected = Object.entries(source).filter(([id]) => included.includes(id));
    writeFileSync(join(stageDir, grants), JSON.stringify(Object.fromEntries(selected)));
    if (selected.some(([, grant]) => grant.pins?.length)) {
      const clients = "stack/kit/clients.json";
      cpSync(join(repoRoot, clients), join(stageDir, clients));
    }
  }

  for (const id of included) {
    if (synthetic && synthetic[id]) {
      const destDir = join(stageDir, directory(id, stageDir));
      mkdirSync(destDir, { recursive: true });
      writeFiles(destDir, synthetic[id]);
    } else {
      // The full ID is the path in the repository and in the staged build.
      const relDir = directory(id, repoRoot);
      cpSync(join(repoRoot, relDir), join(stageDir, relDir), { recursive: true });
    }
  }
  writeFiles(stageDir, extraFiles);
}

function computeExcludedSlices(repoSlices, included, extraExcluded = []) {
  const includedSet = new Set(included);
  const excluded = new Set(extraExcluded);
  for (const id of repoSlices) {
    if (!includedSet.has(id)) excluded.add(id);
  }
  return [...excluded].sort();
}

function verifyConfigurationInStage(
  stageDir,
  repoRoot,
  config,
  repoSlices,
  { extraFiles = {}, lateFiles = {}, skipViteAndVitest = false, useAppSliceEnv = true, runPackageAudit = false } = {},
) {
  const startedAt = Date.now();
  const absRoot = resolve(repoRoot);
  const included = [...config.included].sort();
  const excludedSlices = computeExcludedSlices(repoSlices, included, config.excludedSyntheticSlices ?? []);
  populateStageSlices(stageDir, absRoot, included, config.synthetic ?? {}, extraFiles);

  // 1. Convention discovery
  const discovered = discover(stageDir).sort();
  if (!Object.keys(extraFiles).length) {
    if (discovered.join(",") !== included.join(",")) {
      throw new Error(`${config.name}: discover mismatch: expected [${included.join(", ")}], got [${discovered.join(", ")}]`);
    }
  }

  // 2. VSA boundaries (and optional package audit) on the staged configuration
  if (!Object.keys(extraFiles).length) {
    validateBoundaries(["all"], { root: stageDir });
    if (runPackageAudit) assertPackagesClean({ root: stageDir });
  }

  const binDir = join(absRoot, "node_modules", ".bin");
  const tscBin = join(binDir, "tsc");
  const vitestBin = join(binDir, "vitest");
  const viteBin = join(binDir, "vite");

  let vitestSummary = null;
  let viteSummary = null;

  if (!skipViteAndVitest) {
    const views = included.filter((id) => hasView(id, stageDir));
    // 3. Selective TypeScript check over shared workspace shell + included slices only
    const typesDir = join(stageDir, ".p4-types");
    mkdirSync(typesDir, { recursive: true });
    try {
      const imports = views.map((id, i) =>
        `import V${i} from "../${viewModule(id, stageDir)}";\nconst v${i}: ComponentType<Feature> = V${i};\nvoid v${i};`,
      );
      writeFileSync(
        join(typesDir, "views.ts"),
        [
          'import type { ComponentType } from "react";',
          'import type { Feature } from "@contract";',
          ...imports,
        ].join("\n"),
      );
      const tsConfigPath = join(typesDir, "tsconfig.json");
      writeFileSync(
        tsConfigPath,
        JSON.stringify({
          extends: "../tsconfig.json",
          include: ["views.ts", "../src"],
        }),
      );
      runSync(tscBin, ["-p", tsConfigPath], { cwd: stageDir, env: process.env });
    } finally {
      rmSync(typesDir, { recursive: true, force: true });
    }

    // 4. Selective Vitest run over included slices with short-cycle heavy exclusions
    const vitestRes = runSync(vitestBin, vitestArgs(included, { full: false, includeHeavy: false, root: stageDir }), {
      cwd: stageDir,
      env: process.env,
    });
    const testsMatch = vitestRes.stdout.match(/Tests\s+(\d+)\s+passed/);
    vitestSummary = { passed: testsMatch ? Number(testsMatch[1]) : null };

    // 5. Real Vite production build of shared/main.tsx with manifest & bundle exclusion check
    runSync(viteBin, ["build", "--config", "stack/vite.config.mjs", "--manifest", "--emptyOutDir"], { cwd: stageDir, env: process.env });
    const distDir = join(stageDir, "dist");
    const manifestPath = join(distDir, ".vite", "manifest.json");
    // Vite keys the manifest relative to its root (src/app/web); the checks speak repository paths.
    const manifest = Object.fromEntries(
      Object.entries(JSON.parse(readFileSync(manifestPath, "utf8"))).map(([key, value]) => [
        key.startsWith("../") ? posix.normalize(posix.join("src/app/web", key)) : key,
        value,
      ]),
    );
    const distFiles = walkFiles(distDir).map((full) => {
      const rel = relative(distDir, full).replace(/\\/g, "/");
      const content = /\.(?:js|mjs|css|html|json)$/i.test(rel) ? readFileSync(full, "utf8") : "";
      const bytes = readFileSync(full).byteLength;
      return { rel, content, bytes };
    });
    assertBundleIsolation(
      manifest,
      distFiles,
      included,
      excludedSlices,
      // The folder of every excluded slice is a text marker too.
      [...(config.excludedBundleMarkers ?? []), ...excludedSlices.map((id) => `${directory(id)}/`)],
      config.requiredBundleMarkers ?? [],
      stageDir,
    );
    const totalBytes = distFiles.reduce((sum, f) => sum + f.bytes, 0);
    const candidates = new Set(included.map((id) => `${viewModule(id, stageDir)}.tsx`));
    viteSummary = {
      files: distFiles.length,
      manifestViews: Object.keys(manifest).filter((path) => candidates.has(path)).sort(),
      totalBytes,
    };
  }

  // Files only the Rust build may see: the JS side of the stage (discover) cannot read them.
  for (const [rel, body] of Object.entries(lateFiles)) {
    mkdirSync(dirname(join(stageDir, rel)), { recursive: true });
    writeFileSync(join(stageDir, rel), body);
  }

  // 6. Real Rust selective compile (+ routes.rs audit + Rust catalog & slice tests)
  // Disable incremental dep-graph serialization for throwaway staged builds so
  // changing APP_SLICE across temporary copies stays fast and never bloats target/debug/incremental.
  const rustEnv = {
    ...process.env,
    CARGO_INCREMENTAL: "0",
    // Staged sources have different owners and timestamps. Their artifacts must not replace the main build.
    CARGO_TARGET_DIR: join(absRoot, "target", "isolated-cargo"),
    // The name of the tree built: cargo reruns the build script of a build in another tree.
    HORNHOOF_TREE: stageDir,
  };
  delete rustEnv.APP_SLICE;
  if (useAppSliceEnv) rustEnv.APP_SLICE = included.join(",");

  runSync("cargo", ["build", "--locked", "-p", "app-server"], { cwd: stageDir, env: rustEnv, timeout: 180_000 });
  const cargoBuild = runSync(
    "cargo",
    ["test", "--locked", "-p", "app-server", "--no-run", "--message-format=json"],
    { cwd: stageDir, env: rustEnv, timeout: 180_000 },
  );
  const messages = cargoBuild.stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      try { return JSON.parse(line); } catch { return null; }
    })
    .filter(Boolean);
  const buildScriptMsg = [...messages]
    .reverse()
    .find((m) => m.reason === "build-script-executed" && typeof m.out_dir === "string" && m.package_id?.includes("app-server"));
  const artifactMsg = [...messages]
    .reverse()
    .find((m) => m.reason === "compiler-artifact" && m.target?.name === "app-server" && m.profile?.test && m.executable);
  if (!buildScriptMsg || !artifactMsg) {
    throw new Error(`${config.name}: не удалось получить out_dir или тестовый бинарник app-server`);
  }

  const routesPath = join(buildScriptMsg.out_dir, "routes.rs");
  const routesText = readFileSync(routesPath, "utf8");
  assertRoutesIsolation(routesText, included, excludedSlices);

  const testFilters = useAppSliceEnv
    ? [
        "built_from_the_tree_under_check",
        "tests::catalog_matches_registered_routes",
        "approval_tests::",
        "policy_tests::",
        ...included.map(rustModuleName),
      ]
    : ["built_from_the_tree_under_check", "tests::catalog_matches_registered_routes"];
  const rustTest = runSync(artifactMsg.executable, testFilters, { cwd: stageDir, env: rustEnv });
  const rustPassedMatch = rustTest.stdout.match(/test result: ok\. (\d+) passed; 0 failed;/);
  if (!rustPassedMatch || Number(rustPassedMatch[1]) < 1) {
    throw new Error(`${config.name}: неожиданный вывод Rust-тестов:\n${rustTest.stdout}`);
  }

  return {
    name: config.name,
    label: config.label,
    included,
    excludedSlices,
    excludedMarkersChecked: (config.excludedBundleMarkers ?? []).length,
    vitest: vitestSummary,
    vite: viteSummary,
    rust: {
      appSlice: useAppSliceEnv ? included.join(",") : null,
      testsPassed: Number(rustPassedMatch[1]),
      routesChecked: true,
    },
    durationMs: Date.now() - startedAt,
  };
}

export function verifyConfigurations({ root = REPO_ROOT, names = null } = {}) {
  const absRoot = resolve(root);
  const repoSlices = discover(absRoot);
  const configs = buildReferenceConfigurations(absRoot);
  const selected = names?.length
    ? configs.filter((c) => names.includes(c.name))
    : configs;
  if (!selected.length) {
    throw new Error(`Неизвестная конфигурация: ${names?.join(", ")}. Доступны: ${configs.map((c) => c.name).join(", ")}`);
  }

  const stageDir = createStageSkeleton(absRoot);
  try {
    const results = [];
    for (const config of selected) {
      results.push(verifyConfigurationInStage(stageDir, absRoot, config, repoSlices));
    }
    return { ok: true, configurations: results };
  } finally {
    dropStage(stageDir);
  }
}

export function verifyAppSliceIgnoresBrokenExcludedSlice({ root = REPO_ROOT } = {}) {
  const absRoot = resolve(root);
  const repoSlices = discover(absRoot);
  const minimal = REFERENCE_CONFIGURATIONS.find((c) => c.name === "minimal");
  const stageDir = createStageSkeleton(absRoot);
  try {
    const configWithExcludedBroken = {
      ...minimal,
      excludedSyntheticSlices: [...minimal.excludedSyntheticSlices, SYNTHETIC_BROKEN_ID],
    };
    return verifyConfigurationInStage(stageDir, absRoot, configWithExcludedBroken, repoSlices, {
      skipViteAndVitest: true,
      extraFiles: {
        "src/slices/directions/excluded/broken/feature.json": JSON.stringify({ id: SYNTHETIC_BROKEN_ID, title: "Broken", acceptance: ["never compiled"] }),
        "src/slices/directions/excluded/broken/logic/api.rs": "this is intentionally invalid rust syntax {{{",
        "src/slices/directions/excluded/broken/ui/web/view.tsx": "this is intentionally invalid tsx {{{",
      },
      // A passport that is not even JSON: with APP_SLICE the build must not read it as part of the selection.
      lateFiles: { "src/slices/shared/unreadable/feature.json": "{" },
    });
  } finally {
    dropStage(stageDir);
  }
}

// The same unreadable passport without APP_SLICE is an error of the build, not something to skip.
export function verifyBrokenPassportStopsFullBuild({ root = REPO_ROOT } = {}) {
  const absRoot = resolve(root);
  const repoSlices = discover(absRoot);
  const minimal = REFERENCE_CONFIGURATIONS.find((c) => c.name === "minimal");
  const stageDir = createStageSkeleton(absRoot);
  try {
    verifyConfigurationInStage(stageDir, absRoot, minimal, repoSlices, {
      skipViteAndVitest: true,
      useAppSliceEnv: false,
      lateFiles: { "src/slices/shared/unreadable/feature.json": "{" },
    });
    return false;
  } catch (error) {
    const expected = /unreadable\/feature\.json|EOF while parsing/.test(String(error?.message ?? error));
    if (expected) keptStages.delete(stageDir); // the failure was the point of the probe: nobody reads this stage
    return expected;
  } finally {
    dropStage(stageDir);
  }
}

// Verifies that deleting all optional / non-baseline slices from an isolated copy
// preserves VSA boundaries, package cleanliness (zero false positives), universal
// TypeScript + Vite bundle, and default Rust discovery build (without APP_SLICE).
export function verifyAfterRemovingOptionalSlices({ root = REPO_ROOT } = {}) {
  const absRoot = resolve(root);
  const repoSlices = discover(absRoot);
  // Dynamically pick a standalone optional slice that no other slice references and that is not the sole user of optional packages.
  const allTexts = new Map(repoSlices.map((id) => [id, sliceSourceText(absRoot, id)]));
  const referencedSlugs = new Set();
  for (const text of allTexts.values()) {
    for (const m of text.matchAll(/(?:\.\.\/)+([a-z0-9-]+)\/(?:ui|contract)/g)) referencedSlugs.add(m[1]);
  }
  const removable = repoSlices.find((id) => {
    const slug = id.slice(id.lastIndexOf("/") + 1);
    const text = allTexts.get(id) ?? "";
    const hasOps = existsSync(join(absRoot, directory(id, absRoot), "logic/operations.rs"));
    return !referencedSlugs.has(slug) && !hasOps && !/\bfrom\s+["']three["']|@xterm\/xterm/.test(text);
  });
  if (!removable) {
    throw new Error("Не найден необязательный срез для проверки удаления");
  }
  const removed = [removable];
  const remaining = repoSlices.filter((id) => id !== removable);

  const stageDir = createStageSkeleton(absRoot);
  try {
    const prunedConfig = {
      name: "pruned-universal",
      label: "Универсальная сборка после удаления необязательных пакетов",
      included: remaining,
      synthetic: {},
      excludedSyntheticSlices: removed,
      requiredBundleMarkers: [],
      excludedBundleMarkers: removed.map((id) => `${directory(id, absRoot)}/`),
    };
    const result = verifyConfigurationInStage(stageDir, absRoot, prunedConfig, repoSlices, {
      useAppSliceEnv: false,
      runPackageAudit: true,
    });

    // Negative control on the exact pruned copy: injecting a stale import to a removed slice MUST fail VSA boundaries.
    const removedSlice = removed[0];
    const probeFile = join(stageDir, directory(remaining[0], stageDir), "logic/stale-removed-ref.ts");
    const missing = join(stageDir, viewModule(removedSlice, absRoot));
    const specifier = relative(dirname(probeFile), missing).split("\\").join("/");
    writeFileSync(
      probeFile,
      `import x from "${specifier}";\nexport { x };\n`,
    );
    let caughtStaleImport = false;
    try {
      validateBoundaries(["all"], { root: stageDir });
    } catch {
      caughtStaleImport = true;
    } finally {
      rmSync(probeFile, { force: true });
    }
    if (!caughtStaleImport) {
      throw new Error("Отрицательный контроль не сработал: ссылка на удалённый срез не была отклонена");
    }

    return {
      ...result,
      removedSlices: removed,
      packageAuditPassed: true,
      staleImportRejected: caughtStaleImport,
    };
  } finally {
    dropStage(stageDir);
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  const args = process.argv.slice(2);
  let json = false;
  let includePruned = false;
  const names = [];
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--json") {
      json = true;
    } else if (args[i] === "--with-pruned") {
      includePruned = true;
    } else if (args[i] === "--config" && args[i + 1]) {
      names.push(args[++i]);
    } else if (args[i] === "--list") {
      for (const cfg of REFERENCE_CONFIGURATIONS) {
        console.log(`${cfg.name}\t${cfg.label}\t(${cfg.included.length} срезов)`);
      }
      process.exit(0);
    } else {
      console.error("Использование: node standard/configurations.mjs [--list] [--config <name>] [--with-pruned] [--json]");
      process.exit(1);
    }
  }

  try {
    const summary = verifyConfigurations({ names: names.length ? names : null });
    const pruned = includePruned ? verifyAfterRemovingOptionalSlices() : null;
    if (json) {
      console.log(JSON.stringify(pruned ? { ...summary, pruned } : summary, null, 2));
    } else {
      for (const cfg of summary.configurations) {
        const kb = cfg.vite ? (cfg.vite.totalBytes / 1024).toFixed(1) : "n/a";
        console.log(
          `✔ ${cfg.name} (${cfg.label}) · срезов: ${cfg.included.length} · Vitest: ${cfg.vitest?.passed ?? 0} · Vite: ${cfg.vite?.files ?? 0} файлов (${kb} КиБ) · Rust: ${cfg.rust.testsPassed} тестов · исключено срезов: ${cfg.excludedSlices.length} · ${(cfg.durationMs / 1000).toFixed(1)}с`,
        );
      }
      if (pruned) {
        const kb = pruned.vite ? (pruned.vite.totalBytes / 1024).toFixed(1) : "n/a";
        console.log(
          `✔ ${pruned.name} · удалено: ${pruned.removedSlices.length} (${pruned.removedSlices.join(", ")}) · осталось: ${pruned.included.length} · Vite: ${pruned.vite?.files ?? 0} файлов (${kb} КиБ) · аудит пакетов: OK · отказ при ссылке на удалённый срез: OK`,
        );
      }
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
