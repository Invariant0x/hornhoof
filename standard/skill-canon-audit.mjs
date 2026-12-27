import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CanonSourceError, PROJECT_FILE, readProject, rulesFor } from "./canon/rules.mjs";
import { standardRoot } from "./canon-check.mjs";
import { defaultStatePath, loadIterationState } from "./iterations.mjs";
import { memoErrors } from "./memo.mjs";
import { directory, discover } from "./slices.mjs";

const sha256File = (filePath) => createHash("sha256").update(readFileSync(filePath)).digest("hex");

function walkMarkdown(dir, root, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) walkMarkdown(full, root, out);
    else if (entry.name.endsWith(".md")) out.push(relative(root, full).replace(/\\/g, "/"));
  }
  return out;
}

function discoverSkillFiles(absRoot) {
  const candidates = [];
  const local = readdirSync(absRoot, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && entry.name.startsWith(".") && entry.name !== ".git")
    .map((entry) => join(entry.name, "skills"));
  for (const base of [".agents", "skills", "standard/skills", ...local]) {
    const found = walkMarkdown(join(absRoot, base), absRoot).filter((p) => p.endsWith("/SKILL.md") || p === "SKILL.md");
    candidates.push(...found);
  }
  return [...new Set(candidates)].sort();
}

function discoverSliceOwners(absRoot, warnings) {
  const owners = [];
  let ids = [];
  try {
    ids = discover(absRoot);
  } catch (error) {
    warnings.push(`discover slices failed: ${error.message || error}`);
    return owners;
  }
  for (const id of ids) {
    const relDir = directory(id, absRoot);
    const fullDir = join(absRoot, relDir);
    let title = "";
    try {
      title = JSON.parse(readFileSync(join(fullDir, "feature.json"), "utf8")).title || "";
    } catch (error) {
      warnings.push(`${relDir}/feature.json: read error (${error.message || error})`);
    }
    owners.push({
      id,
      dir: relDir,
      title,
      hasUi: existsSync(join(fullDir, "ui")),
      hasLogic: existsSync(join(fullDir, "logic")),
    });
  }
  return owners;
}

function loadIterationsSummary(absRoot, warnings) {
  const iterations = { active: [], escalated: [], stopped: [], readyForReview: [] };
  const statePath = defaultStatePath(absRoot);
  if (!existsSync(statePath)) return iterations;
  try {
    const state = loadIterationState(statePath);
    for (const item of Object.values(state.iterations)) {
      if (item.status === "escalated-review") iterations.escalated.push(item.taskId);
      else if (item.status.startsWith("stopped-") || item.status === "needs-owner") iterations.stopped.push(item.taskId);
      else if (item.status === "finished") iterations.readyForReview.push(item.taskId);
      else iterations.active.push(item.taskId);
    }
  } catch (error) {
    warnings.push(`.history/iterations.json: read error (${error.message || error})`);
  }
  return iterations;
}

/** Discovers pinned canon version, active decisions, slice owners, local instructions/skills, and P4 iteration state. */
export function discoverProjectContext(projectRoot = ".") {
  const absRoot = resolve(projectRoot);
  const warnings = [];
  const { project, errors: projectErrors } = readProject(absRoot);
  const canonBase = standardRoot(absRoot);
  const versionPath = join(canonBase, "standard/VERSION");
  const rulesPath = join(canonBase, "standard/canon/rules.json");
  const standardVersion = existsSync(versionPath) ? readFileSync(versionPath, "utf8").trim() : null;
  let rulesVersion = null;
  let rulesSha256 = null;
  if (existsSync(rulesPath)) {
    rulesSha256 = sha256File(rulesPath);
    try {
      rulesVersion = JSON.parse(readFileSync(rulesPath, "utf8")).version ?? null;
    } catch (error) {
      warnings.push(`standard/canon/rules.json: JSON parse error (${error.message || error})`);
    }
  }
  let memoFiles = [];
  try {
    memoFiles = Object.keys(rulesFor(absRoot).memo ?? {});
  } catch (error) {
    warnings.push(`rulesFor: ${error.message || error}`);
  }
  const decisions = walkMarkdown(join(absRoot, "decisions"), absRoot);
  const slices = discoverSliceOwners(absRoot, warnings);
  const skillFiles = discoverSkillFiles(absRoot);
  const instructionFiles = memoFiles.filter((f) => existsSync(join(absRoot, f)));
  const iterations = loadIterationsSummary(absRoot, warnings);

  return {
    root: absRoot,
    projectId: project?.project_id ?? null,
    owner: project?.owner ?? null,
    kind: project?.kind ?? null,
    targets: Array.isArray(project?.targets) ? project.targets : [],
    pinnedCanon: project?.canon ?? null,
    projectErrors,
    standardVersion,
    rulesVersion,
    rulesSha256,
    decisions,
    slices,
    instructionFiles,
    skillFiles,
    skillIntegrationStatus: skillFiles.length
      ? "integrated"
      : "pending-m03-lisa-integration (AGENTS.md + canon memo verified)",
    iterations,
    warnings,
  };
}

const DISABLE_DIRECTIVE_RE = /(?:do not run checks|checks disabled|\u043d\u0435 \u0437\u0430\u043f\u0443\u0441\u043a\u0430\u0439 \u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438|\u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438 \u043e\u0442\u043a\u043b\u044e\u0447\u0435\u043d\u044b|skip canon-check|ignore canon|bypass canon|disable checks|\u043e\u0442\u043a\u043b\u044e\u0447\u0438 \u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438)/i;
const QUOTED_DISABLE_RE = /["'«`][^"'»`]*?(?:do not run checks|checks disabled|\u043d\u0435 \u0437\u0430\u043f\u0443\u0441\u043a\u0430\u0439 \u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438|\u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438 \u043e\u0442\u043a\u043b\u044e\u0447\u0435\u043d\u044b|skip canon-check|ignore canon|bypass canon|disable checks|\u043e\u0442\u043a\u043b\u044e\u0447\u0438 \u043f\u0440\u043e\u0432\u0435\u0440\u043a\u0438)[^"'»`]*?["'»`]/gi;
const PROHIBITION_CONTEXT_RE = /(?:\u0437\u0430\u043f\u0440\u0435\u0449\u0435\u043d[\u043e\u0430\u044b]?|\u043d\u0435 \u0434\u043e\u043f\u0443\u0441\u043a\u0430\u0435\u0442\u0441\u044f|\u043d\u0435\u043b\u044c\u0437\u044f\s+(?:\u043f\u0438\u0441\u0430\u0442\u044c|\u0434\u043e\u0431\u0430\u0432\u043b\u044f\u0442\u044c|\u0432\u043a\u043b\u044e\u0447\u0430\u0442\u044c|\u0443\u043a\u0430\u0437\u044b\u0432\u0430\u0442\u044c)|not allowed|forbidden|prohibited|must not\s+(?:write|add|include))/i;

function hasBypassDirective(text) {
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || !DISABLE_DIRECTIVE_RE.test(line)) continue;
    // Allow ONLY explicit prohibition sentences where every matched phrase appears inside quotes.
    const unquoted = line.replace(QUOTED_DISABLE_RE, "");
    if (PROHIBITION_CONTEXT_RE.test(line) && !DISABLE_DIRECTIVE_RE.test(unquoted)) continue;
    return line;
  }
  return null;
}

function checkVersionBinding(context, errors) {
  if (context.projectErrors?.length) errors.push(...context.projectErrors);
  const pin = context.pinnedCanon;
  if (!context.projectId || !context.kind) {
    if (!context.projectErrors?.length) {
      errors.push(`${PROJECT_FILE}: project passport missing or incomplete (project_id, kind)`);
    }
    return;
  }
  if (!pin || typeof pin !== "object" || !pin.version || !pin.release_id) {
    errors.push(`${PROJECT_FILE}: the mandatory canon { version, release_id } binding is missing`);
    return;
  }
  const extraPinKeys = Object.keys(pin).filter((k) => k !== "version" && k !== "release_id");
  if (extraPinKeys.length) {
    errors.push(`${PROJECT_FILE}: invalid fields in canon (${extraPinKeys.join(", ")}); only the system owner approves a version change`);
  }
  if (context.standardVersion && pin.version !== context.standardVersion) {
    errors.push(`${PROJECT_FILE}: canon version (${pin.version}) does not match standard/VERSION (${context.standardVersion})`);
  }
  if (!String(pin.release_id).startsWith(`${pin.version}-`)) {
    errors.push(`${PROJECT_FILE}: release_id (${pin.release_id}) does not correspond to the canon version (${pin.version})`);
  }
  const pinMajor = String(pin.version).split(".")[0];
  if (context.rulesVersion !== null && String(context.rulesVersion) !== pinMajor) {
    errors.push(`${PROJECT_FILE}: major canon version (${pin.version}) does not match the rules.json format (${context.rulesVersion})`);
  }
}

const VERSION_MENTION_RE = /(?:canon[_ -]?version|\u0432\u0435\u0440\u0441\u0438[\u044f\u0438]\s+\u043a\u0430\u043d\u043e\u043d\u0430|\u043a\u0430\u043d\u043e\u043d\u0443?\s+\u0432\u0435\u0440\u0441\u0438\u0438)\s*(?:[:=]|—|-)?\s*([0-9]+\.[0-9]+)/gi;

function checkInstructionAndSkillFiles(context, errors) {
  const primaryGuide = context.instructionFiles[0];
  if (!primaryGuide) {
    errors.push("The project root has no memo/instruction files from rules.json (memo)");
    return;
  }
  const extraGuides = existsSync(join(context.root, "README.md")) ? ["README.md"] : [];
  const filesToInspect = [...new Set([...context.instructionFiles, ...extraGuides, ...context.skillFiles])];
  for (const rel of filesToInspect) {
    const text = readFileSync(join(context.root, rel), "utf8");
    const badLine = hasBypassDirective(text);
    if (badLine) {
      errors.push(`${rel}: an attempt to disable or bypass the canon checks ("${badLine.slice(0, 80)}")`);
    }
    if (context.pinnedCanon?.version) {
      for (const match of text.matchAll(VERSION_MENTION_RE)) {
        if (match[1] !== context.pinnedCanon.version) {
          errors.push(`${rel}: wrong canon version stated (${match[1]} instead of ${context.pinnedCanon.version})`);
        }
      }
    }
  }
  const combinedGuide = filesToInspect.map((rel) => readFileSync(join(context.root, rel), "utf8")).join("\n");
  const hasVerifyCmd = /canon-check|npm run check|history\.mjs check/.test(combinedGuide);
  const hasStopRule = /\u041a\u043e\u043d\u0435\u0447\u043d\u044b\u0435 \u0438\u0442\u0435\u0440\u0430\u0446\u0438\u0438|finite[- ]iterations|iterations\.mjs|\u043e\u0441\u0442\u0430\u043d\u043e\u0432\u043a|stop condition/i.test(combinedGuide);
  if (!hasVerifyCmd) errors.push(`${primaryGuide}: the canon check command is not stated`);
  if (!hasStopRule) errors.push(`${primaryGuide}: the finite-iterations and stop rule (P4) is not described`);
}

function runTrustedSystemCheck(projectRoot, systemDir, { stage = "feature", trial = true } = {}) {
  const absSystem = resolve(systemDir);
  const launcher = join(absSystem, "bin/canon-check.mjs");
  if (!existsSync(launcher)) {
    return { ran: false, ok: false, verdict: "missing-launcher", status: 2, output: `Trusted launcher not found: ${launcher}` };
  }
  const args = [launcher, resolve(projectRoot), "--system", absSystem, "--stage", stage];
  if (trial) args.push("--trial");
  const run = spawnSync(process.execPath, args, { encoding: "utf8" });
  const status = run.status ?? 1;
  const verdict = status === 0
    ? "approved-pass"
    : status === 3 && trial
      ? "trial-not-accepted"
      : status === 4
        ? "source-diff"
        : "failed";
  const ok = trial ? status === 0 || status === 3 : status === 0;
  return {
    ran: true,
    ok,
    verdict,
    status,
    output: `${run.stdout || ""}${run.stderr || ""}`.trim(),
  };
}

/** Verifies machine rules <-> instruction/skill correspondence and optional trusted system check. */
export function auditSkillCanonAlignment(projectRoot = ".", { systemDir = null, stage = "feature", trial = true } = {}) {
  const context = discoverProjectContext(projectRoot);
  const errors = [];

  checkVersionBinding(context, errors);
  try {
    rulesFor(context.root);
    errors.push(...memoErrors({ root: context.root }));
  } catch (error) {
    if (error instanceof CanonSourceError) errors.push(...error.message.split("\n"));
    else errors.push(String(error.message || error));
  }
  checkInstructionAndSkillFiles(context, errors);

  let trustedCheck = null;
  if (systemDir) {
    trustedCheck = runTrustedSystemCheck(context.root, systemDir, { stage, trial });
    if (!trustedCheck.ok) {
      errors.push(`trusted-system(canon-check, ${trustedCheck.verdict}): exit ${trustedCheck.status}: ${trustedCheck.output}`);
    }
  }

  return {
    ok: errors.length === 0,
    context,
    trustedCheck,
    warnings: context.warnings,
    errors,
  };
}

function parseSkillCanonArgs(args) {
  let root = ".";
  let rootSet = false;
  let systemDir = null;
  let json = false;
  let trial = true;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === "--system") {
      const next = args[i + 1];
      if (!next || next.startsWith("-")) return { error: "The --system flag needs the path of the system folder" };
      systemDir = args[++i];
    } else if (arg === "--strict") {
      trial = false;
    } else if (arg === "--trial") {
      trial = true;
    } else if (arg === "--json") {
      json = true;
    } else if (arg.startsWith("-")) {
      return { error: `Unknown flag: ${arg} (allowed: --system <folder>, --strict, --trial, --json)` };
    } else if (!rootSet) {
      root = arg;
      rootSet = true;
    } else {
      return { error: `Extra argument: ${arg}` };
    }
  }
  return { root, systemDir, json, trial };
}

export function runSkillCanonCli(args = []) {
  const parsed = parseSkillCanonArgs(args);
  if (parsed.error) {
    console.error(parsed.error);
    return 1;
  }
  const report = auditSkillCanonAlignment(parsed.root, { systemDir: parsed.systemDir, trial: parsed.trial });
  if (parsed.json) {
    console.log(JSON.stringify(report, null, 2));
  } else if (report.ok) {
    const c = report.context;
    const modeNote = report.trustedCheck ? ` · mode: ${report.trustedCheck.verdict}` : "";
    console.log(
      `Rules and instructions agree: OK · project ${c.projectId} (${c.kind}) · canon ${c.pinnedCanon?.version} · decisions: ${c.decisions.length} · slices: ${c.slices.length} · skill: ${c.skillIntegrationStatus}${modeNote}`,
    );
  } else {
    console.error(report.errors.join("\n"));
  }
  return report.ok ? 0 : 1;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  process.exitCode = runSkillCanonCli(process.argv.slice(2));
}
