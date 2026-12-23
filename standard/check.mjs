import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { affected } from "./affected.mjs";
import { validateBoundaries } from "./boundaries.mjs";
import { frozenReport } from "./frozen.mjs";
import { validateCanon, validateClean, validateMerged } from "./canon.mjs";
import { buildCheckPlan, toolTestFiles } from "./cycle.mjs";
import {
  assertIterationRunnable,
  collectGitTreeSnapshot,
  computeAttemptKey,
  recordAttempt,
  runIterationCli,
} from "./iterations.mjs";
import { assertPackagesClean } from "./packages.mjs";
import { auditQuality, formatQualityReport } from "./quality.mjs";
import { runSkillCanonCli } from "./skill-canon-audit.mjs";
import { directory, viewModule } from "./slices.mjs";

// The tree the checks run in: cargo reruns the build script of `app-server` when another tree built over its output.
const TREE = process.cwd();

// The timeout includes compilation. Stop the entire subprocess group on POSIX.
function run(command, args, id, timeoutMs = 180_000) {
  const env = { ...process.env, HORNHOOF_TREE: TREE };
  delete env.APP_SLICE;
  if (id) env.APP_SLICE = id;
  const detached = process.platform !== "win32";
  return new Promise((done, fail) => {
    const child = spawn(command, args, { env, detached, stdio: "inherit" });
    const stop = () => {
      if (child.pid && child.exitCode === null) {
        if (detached) process.kill(-child.pid, "SIGKILL");
        else child.kill("SIGKILL");
      }
    };
    const timeout = setTimeout(stop, timeoutMs);
    process.once("SIGINT", stop);
    process.once("SIGTERM", stop);
    child.once("error", fail);
    child.once("close", (code, signal) => {
      clearTimeout(timeout);
      process.off("SIGINT", stop);
      process.off("SIGTERM", stop);
      if (code === 0) done();
      else fail(new Error(`${command} ${args.join(" ")}: ${signal ?? code}`));
    });
  });
}

// Type-check just these roots, including the lazy module's default export.
async function types(ids, full) {
  mkdirSync("target", { recursive: true });
  const temp = mkdtempSync("target/types-");
  try {
    const imports = ids.filter((id) => existsSync(viewModule(id) + ".tsx")).map((id, i) =>
      `import V${i} from "../../${viewModule(id)}";\nconst v${i}: ComponentType<Feature> = V${i};`);
    writeFileSync(join(temp, "views.ts"), [
      'import type { ComponentType } from "react";',
      'import type { Feature } from "@contract";',
      ...imports,
    ].join("\n"));
    const roots = full ? ["src"] : ids.map((id) => directory(id));
    const config = join(temp, "tsconfig.json");
    writeFileSync(config, JSON.stringify({
      extends: "../../tsconfig.json",
      include: ["views.ts", ...roots.map((root) => "../../" + root)],
    }));
    await run("tsc", ["-p", config]);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}

async function check(targets) {
  const plan = buildCheckPlan(targets);
  if (plan.mode === "empty") { console.log("Изменений кода нет."); return; }
  console.log("Проверка:", targets.join(", "));

  if (plan.mode === "canon") {
    validateCanon();
    validateBoundaries(["all"]);
    console.log("Дерево, владение данными, контракты и повторы кода прошли проверку");
    const frozen = frozenReport().lines;
    console.log(frozen.length ? "Заморожено (standard/frozen.json):\n  " + frozen.join("\n  ") : "Заморожено (standard/frozen.json): нет");
    return;
  }

  if (plan.mode === "clean") {
    validateClean();
    console.log("Структура и границы в чистой копии HEAD прошли проверку");
    return;
  }

  if (plan.mode === "merged") {
    if (!targets[1]) throw new Error("Укажите ветку или SHA: npm run check -- merged <ветка>");
    validateMerged(targets[1]);
    console.log(`Объединённая версия с ${targets[1]}: OK`);
    return;
  }

  if (plan.mode === "packages") {
    const result = assertPackagesClean();
    console.log(
      `Аудит пакетов: OK · npm (${result.npm.dependencies.length} runtime, ${result.npm.devDependencies.length} dev) · Cargo (${result.cargo.members.length} crates)`,
    );
    return;
  }

  if (plan.mode === "configs") {
    await run(process.execPath, ["--test", "standard/configurations.test.mjs"], null, 480_000);
    return;
  }

  if (plan.mode === "quality") {
    const report = auditQuality({ base: targets[1] || "HEAD" });
    console.log(formatQualityReport(report));
    if (!report.ok) throw new Error("Проверка качества кода выявила блокирующие нарушения");
    return;
  }

  if (plan.runBoundaries) validateBoundaries(targets);
  if (plan.runCanon) validateCanon(plan.mode === "all" ? {} : { ids: plan.sliceIds });
  if (plan.runPackageAudit) assertPackagesClean();
  if (plan.mode === "core") return run("cargo", plan.cargoArgs);

  const full = plan.mode === "all";
  if (full) validateClean({ optional: true });
  const stepTimeout = full ? 480_000 : 180_000;
  // The module-runner subprocess must come from this build, even on the first run.
  const worker = plan.workerBuildArgs
    ? run("cargo", plan.workerBuildArgs, plan.appSlice, stepTimeout)
    : Promise.resolve();
  const jobs = [
    worker.then(() =>
      run("cargo", plan.cargoArgs, plan.appSlice, stepTimeout)),
    types(plan.sliceIds, full),
    ...(plan.vitestArgs ? [run("vitest", plan.vitestArgs, null, stepTimeout)] : []),
  ];
  const results = await Promise.allSettled(jobs);
  for (const result of results) if (result.status === "rejected") throw result.reason;

  // Run tool tests (including 4-configuration Cargo builds) after workspace Cargo completes to avoid lock contention.
  if (plan.runToolTests) await run(process.execPath, ["--test", ...toolTestFiles()], null, stepTimeout);
  if (plan.runViteBuild) await run("vite", ["build", "--config", "stack/vite.config.mjs"], null, stepTimeout);
}

function stripIterationFlag(argv) {
  let iterationId = process.env.HORNHOOF_ITERATION || null;
  const cleaned = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--iteration") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) throw new Error("Флаг --iteration требует идентификатор итерации");
      iterationId = argv[++i];
    } else {
      cleaned.push(argv[i]);
    }
  }
  return { iterationId, cleaned };
}

function recordIterationCheck(iterationId, base, cleaned, startedAt, checkError) {
  const { treeFingerprint, touchedPaths } = collectGitTreeSnapshot({ root: TREE, base });
  const commandLabel = cleaned.join(" ") || "changed";
  const recorded = recordAttempt(iterationId, {
    attemptKey: computeAttemptKey({ taskId: iterationId, command: commandLabel, treeFingerprint }),
    command: `check ${commandLabel}`,
    checkPassed: !checkError,
    durationMinutes: Number(((Date.now() - startedAt) / 60_000).toFixed(4)),
    failureFingerprint: checkError ? checkError.message.split("\n")[0].slice(0, 160) : null,
    touchedPaths,
  });
  if (!recorded.ok) {
    console.error(`Остановка итерации «${iterationId}»: ${recorded.errors.join("\n")}`);
    return recorded.exitCode;
  }
  return 0;
}

async function runCli() {
  const rawArgs = process.argv.slice(2);
  if (rawArgs[0] === "iteration") {
    process.exitCode = runIterationCli(rawArgs.slice(1));
    return;
  }
  if (rawArgs[0] === "canon-skill") {
    process.exitCode = runSkillCanonCli(rawArgs.slice(1));
    return;
  }
  const { iterationId, cleaned } = stripIterationFlag(rawArgs);
  const [target = "changed", base, ...rest] = cleaned;
  if (rest.length || (!["changed", "quality", "merged"].includes(target) && base)) {
    throw new Error("Укажите одну цель проверки");
  }
  let iterationBase = null;
  if (iterationId) {
    const gate = assertIterationRunnable(iterationId);
    if (!gate.ok) {
      console.error(`Отказ по итерации «${iterationId}»: ${gate.reason}`);
      process.exitCode = gate.exitCode;
      return;
    }
    iterationBase = gate.iteration?.base ?? null;
  }
  const startedAt = Date.now();
  let checkError = null;
  try {
    await check(target === "changed" ? affected(base) : base ? [target, base] : [target]);
  } catch (error) {
    checkError = error;
  }
  let stopCode = 0;
  if (iterationId) stopCode = recordIterationCheck(iterationId, iterationBase, cleaned, startedAt, checkError);
  if (checkError) {
    console.error(checkError.message);
    process.exitCode = stopCode || 1;
  } else if (stopCode) {
    process.exitCode = stopCode;
  }
}

try {
  await runCli();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
