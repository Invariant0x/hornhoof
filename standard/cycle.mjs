import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { directory, discover } from "./slices.mjs";

export const HEAVY_VITEST_EXCLUDES = Object.freeze([
  "**/*.balance.test.*",
  "**/*.heavy.test.*",
  "**/*.slow.test.*",
  "**/*.long.test.*",
  "**/balance/**/*.test.*",
  "**/balance/**/*.spec.*",
]);

export const HEAVY_RUST_SKIP_FILTERS = Object.freeze([
  "balance_sweep",
  "heavy_balance",
  "heavy_",
]);

const HEAVY_PATH_RE = /(?:^|\/)(?:balance\/[^/]+\.(?:test|spec)\.[^/]+|[^/]+\.(?:balance|heavy|slow|long)\.(?:test|spec)\.[^/]+)$/i;

export function isHeavyTestPath(relPath) {
  return HEAVY_PATH_RE.test(relPath.replace(/\\/g, "/"));
}

export function vitestArgs(ids, { full = false, includeHeavy = false, root = "." } = {}) {
  const excludes = includeHeavy ? [] : HEAVY_VITEST_EXCLUDES.flatMap((glob) => ["--exclude", glob]);
  const filters = full ? [] : ids.map((id) => directory(id, root) + "/");
  return ["run", "--config", "stack/vite.config.mjs", ...excludes, ...filters];
}

// Heavy 4-configuration Cargo+Vite matrix runs as its own profile (`npm run check -- configs`).
const HEAVY_TOOL_TESTS = new Set(["configurations.test.mjs"]);
// The installer of this application has its own tests; a project made from the canon has no installer.
const INSTALLER_TESTS = "stack/kit/bootstrap.test.mjs";

/** The tool tests of the full cycle: the standard's own and, where the project has an installer, the installer's. */
export function toolTestFiles(root = ".") {
  const own = readdirSync(join(root, "standard"))
    .filter((file) => file.endsWith(".test.mjs") && !HEAVY_TOOL_TESTS.has(file))
    .sort()
    .map((file) => `standard/${file}`);
  return existsSync(join(root, INSTALLER_TESTS)) ? [...own, INSTALLER_TESTS] : own;
}

export function cargoTestArgs({ full = false, includeHeavy = false } = {}) {
  const base = full
    ? ["test", "--locked", "--workspace"]
    : ["test", "--locked", "-p", "app-server"];
  if (includeHeavy) return [...base, "--", "--include-ignored"];
  return [...base, "--", ...HEAVY_RUST_SKIP_FILTERS.flatMap((name) => ["--skip", name])];
}

function basePlan(mode, targets, overrides = {}) {
  return {
    mode,
    targets,
    sliceIds: [],
    appSlice: null,
    runBoundaries: false,
    runCanon: false,
    runPackageAudit: false,
    cargoArgs: null,
    workerBuildArgs: null,
    vitestArgs: null,
    runTypes: false,
    runToolTests: false,
    runViteBuild: false,
    runConfigurations: false,
    heavyExcluded: true,
    ...overrides,
  };
}

export function buildCheckPlan(targets, { root = "." } = {}) {
  if (!targets || !targets.length) return basePlan("empty", []);

  const head = targets[0];
  if (head === "core") {
    return basePlan("core", targets, {
      runBoundaries: true,
      cargoArgs: ["test", "--locked", "-p", "app-core", "--", ...HEAVY_RUST_SKIP_FILTERS.flatMap((n) => ["--skip", n])],
    });
  }
  if (head === "packages") return basePlan("packages", targets, { runPackageAudit: true });
  if (head === "configs") return basePlan("configs", targets, { runConfigurations: true, heavyExcluded: false });
  if (head === "canon" || head === "merged" || head === "clean") return basePlan(head, targets, { runCanon: true });
  if (head === "iteration" || head === "canon-skill") return basePlan(head, targets);
  if (head === "quality") {
    return basePlan("quality", targets, { runBoundaries: true, runCanon: true, runPackageAudit: true });
  }

  const full = head === "all";
  const sliceIds = full ? discover(root) : targets;
  const hasWebTests = full || sliceIds.some(id => {
    const base = join(root, directory(id, root));
    return !existsSync(base) || readdirSync(base, { recursive: true }).some(name => /\.test\.tsx?$/.test(name));
  });
  return basePlan(full ? "all" : "short", targets, {
    sliceIds,
    appSlice: full ? null : sliceIds.join(","),
    runBoundaries: true,
    runCanon: true,
    runPackageAudit: full,
    cargoArgs: cargoTestArgs({ full, includeHeavy: false }),
    workerBuildArgs: ["build", "--locked", "-p", "app-server"],
    vitestArgs: hasWebTests ? vitestArgs(sliceIds, { full, includeHeavy: false, root }) : null,
    runTypes: true,
    runToolTests: full,
    runViteBuild: full,
  });
}

export function assertShortCycleExcludesHeavy(plan) {
  if (plan.mode !== "short") throw new Error(`Expected short cycle mode, got ${plan.mode}`);
  if (!plan.heavyExcluded) throw new Error("Short cycle must exclude heavy tests");
  if (plan.runViteBuild) throw new Error("Short cycle must not run full vite build");
  if (plan.runToolTests) throw new Error("Short cycle must not run full tool test suite");
  if (plan.runConfigurations) throw new Error("Short cycle must not run 4-configuration matrix");
  if (plan.cargoArgs.includes("--workspace")) throw new Error("Short cycle must not run cargo --workspace");
  if (plan.cargoArgs.includes("--ignored") || plan.cargoArgs.includes("--include-ignored")) {
    throw new Error("Short cycle must not run #[ignore] heavy Rust tests");
  }
  for (const skip of HEAVY_RUST_SKIP_FILTERS) {
    if (!plan.cargoArgs.includes(skip)) throw new Error(`Short cycle missing Rust skip filter: ${skip}`);
  }
  for (const glob of HEAVY_VITEST_EXCLUDES) {
    if (plan.vitestArgs && !plan.vitestArgs.includes(glob)) throw new Error(`Short cycle missing Vitest exclude: ${glob}`);
  }
}
