import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  assertIterationRunnable,
  collectGitTreeSnapshot,
  finishIteration,
  gateIteration,
  loadIterationState,
  queueSummary,
  recordAttempt,
  recordBlockReview,
  runIterationCli,
  startIteration,
} from "./iterations.mjs";

const REPO_ROOT = fileURLToPath(new URL("..", import.meta.url));

function makeSpec(overrides = {}) {
  return {
    taskId: "iter-alpha",
    title: "Prevent a regression",
    author: "stream-2",
    goal: "Fix the confirmed defect",
    base: "6894ec98ba35404aa7e3838fdba3e513df49e8ac",
    baseline: { metric: "ms", value: 1000, repro: "node --test fails" },
    expectedOutcome: "The defect is gone and checks pass",
    allowedRisk: "Local change in standard/",
    scope: ["standard/"],
    budget: { maxAttempts: 4, maxMinutes: 30, maxCommandRuns: 10, maxNoProgress: 2 },
    stopCondition: "Goal reached or budget or progress limit reached",
    ...overrides,
  };
}

function makeTempState(t) {
  const dir = mkdtempSync(join(tmpdir(), "p4-iter-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return { dir, statePath: join(dir, "iterations.json") };
}

test("start validates mandatory passport fields and pauses for owner decision when required", (t) => {
  const { statePath } = makeTempState(t);

  const invalid = startIteration({ taskId: "broken" }, { statePath });
  assert.equal(invalid.ok, false);
  assert.equal(invalid.exitCode, 2);
  assert.ok(invalid.errors.length >= 4);

  const ownerWait = startIteration(
    makeSpec({ taskId: "need-owner-1", requiresOwnerDecision: true, ownerQuestion: "Change the storage format?" }),
    { statePath },
  );
  assert.equal(ownerWait.ok, false);
  assert.equal(ownerWait.exitCode, 3);
  assert.equal(ownerWait.iteration.status, "needs-owner");
  assert.equal(assertIterationRunnable("need-owner-1", { statePath }).exitCode, 3);
});

test("root-cause 1/2/3-strike rule persists across restart, rename, author switch, and isolates different causes and tasks", (t) => {
  const { statePath } = makeTempState(t);

  // 1st occurrence: repro-and-verify
  const first = startIteration(
    makeSpec({
      taskId: "fix-1",
      author: "alice",
      rootCause: { cause: "missing-realpath", context: "cli-entry", eventKey: "case-1" },
    }),
    { statePath },
  );
  assert.equal(first.ok, true);
  assert.equal(first.iteration.policy, "repro-and-verify");

  // Retrying the exact same eventKey after restart / rename does NOT duplicate count
  const retrySame = startIteration(
    makeSpec({
      taskId: "fix-1",
      title: "Renamed after restart",
      author: "bob",
      rootCause: { cause: "missing-realpath", context: "cli-entry", eventKey: "case-1" },
    }),
    { statePath },
  );
  assert.equal(retrySame.ok, true);
  assert.equal(retrySame.rootCause.count, 1);
  assert.equal(retrySame.rootCause.deduplicated, true);

  // 2nd distinct occurrence (different author & taskId): analyze-with-history, requires priorDecisionRef
  const second = startIteration(
    makeSpec({
      taskId: "fix-2",
      author: "bob",
      rootCause: { cause: "missing-realpath", context: "cli-entry", eventKey: "case-2" },
    }),
    { statePath },
  );
  assert.equal(second.ok, true);
  assert.equal(second.iteration.policy, "analyze-with-history");
  const missingPrior = finishIteration(
    "fix-2",
    { outcome: "delivered", evidence: "ok", beforeAfter: "1->0", checksPassed: true, controlsVerified: true },
    { statePath },
  );
  assert.equal(missingPrior.ok, false);
  assert.match(missingPrior.errors.join("\n"), /prior-decision|previous decision/i);

  // Different cause in the SAME file/context does NOT collide with missing-realpath
  const otherCause = startIteration(
    makeSpec({
      taskId: "other-cause",
      author: "carol",
      rootCause: { cause: "flag-parsing", context: "cli-entry", eventKey: "case-other-1" },
    }),
    { statePath },
  );
  assert.equal(otherCause.ok, true);
  assert.equal(otherCause.iteration.policy, "repro-and-verify");

  // 3rd occurrence (even by another executor with new name) escalates to mandatory block review
  const third = startIteration(
    makeSpec({
      taskId: "fix-3-renamed",
      author: "dave",
      rootCause: { cause: "missing-realpath", context: "cli-entry", eventKey: "case-3" },
    }),
    { statePath },
  );
  assert.equal(third.ok, false);
  assert.equal(third.exitCode, 2);
  assert.equal(third.iteration.status, "escalated-review");

  // Reloading from disk confirms escalation survived restart and independent task stays unblocked
  const reloaded = loadIterationState(statePath);
  assert.equal(reloaded.rootCauses["missing-realpath::cli-entry"].escalated, true);
  assert.equal(assertIterationRunnable("fix-3-renamed", { statePath }).exitCode, 2);
  assert.equal(assertIterationRunnable("other-cause", { statePath }).ok, true);
  const queue = queueSummary({ statePath });
  assert.ok(queue.escalated.includes("fix-3-renamed"));
  assert.equal(queue.nextUnblocked, "other-cause");

  // Author cannot self-approve the block review; independent reviewer unblocks it
  const selfReview = recordBlockReview("fix-3-renamed", { reviewer: "dave", decision: "ok", statePath });
  assert.equal(selfReview.ok, false);
  assert.equal(selfReview.exitCode, 2);
  const independent = recordBlockReview("fix-3-renamed", {
    reviewer: "lisa",
    decision: "Use isCliEntry for every CLI entry point",
    statePath,
  });
  assert.equal(independent.ok, true);
  assert.equal(independent.iteration.status, "active");
  assert.equal(independent.iteration.policy, "post-review-redesign");
});

test("a review brings back no task that stopped without an escalated cause", (t) => {
  const { statePath } = makeTempState(t);
  const rootCause = { cause: "one-off", context: "cli", evidence: "seen once" };
  startIteration(makeSpec({ rootCause, budget: { maxAttempts: 1, maxMinutes: 30, maxCommandRuns: 1, maxNoProgress: 1 } }), { statePath });
  recordAttempt("iter-alpha", { command: "node --test", checkPassed: false, metricValue: 1000 }, { statePath });
  const before = loadIterationState(statePath).iterations["iter-alpha"].status;
  assert.notEqual(before, "active");
  assert.equal(recordBlockReview("iter-alpha", { reviewer: "lisa", decision: "go on", statePath }).ok, false);
  assert.equal(loadIterationState(statePath).iterations["iter-alpha"].status, before);
});

test("stops cleanly on budget exhaustion, no measurable progress, and out-of-scope edits without duplicating retries", (t) => {
  const { statePath } = makeTempState(t);

  // No-progress stop + attempt deduplication
  startIteration(makeSpec({ taskId: "no-prog", budget: { maxAttempts: 5, maxMinutes: 30, maxCommandRuns: 10, maxNoProgress: 2 } }), { statePath });
  const a1 = recordAttempt("no-prog", { attemptKey: "k1", checkPassed: false, metricValue: 1000, failureFingerprint: "err-A" }, { statePath });
  assert.equal(a1.ok, true);
  const a1Dup = recordAttempt("no-prog", { attemptKey: "k1", checkPassed: false, metricValue: 1000, failureFingerprint: "err-A" }, { statePath });
  assert.equal(a1Dup.ok, true);
  assert.equal(a1Dup.deduplicated, true);
  assert.equal(a1Dup.iteration.attemptsUsed, 1);

  const a2 = recordAttempt("no-prog", { attemptKey: "k2", checkPassed: false, metricValue: 1000, failureFingerprint: "err-A" }, { statePath });
  assert.equal(a2.ok, false);
  assert.equal(a2.exitCode, 3);
  assert.equal(a2.iteration.status, "stopped-no-progress");

  // Budget stop
  startIteration(makeSpec({ taskId: "budget-stop", budget: { maxAttempts: 2, maxMinutes: 10, maxCommandRuns: 5, maxNoProgress: 5 } }), { statePath });
  assert.equal(recordAttempt("budget-stop", { attemptKey: "b1", metricValue: 900, durationMinutes: 2 }, { statePath }).ok, true);
  const b2 = recordAttempt("budget-stop", { attemptKey: "b2", metricValue: 800, durationMinutes: 2 }, { statePath });
  assert.equal(b2.ok, false);
  assert.equal(b2.exitCode, 3);
  assert.equal(b2.iteration.status, "stopped-budget");

  // Out-of-scope / authority stop
  startIteration(makeSpec({ taskId: "scope-stop", scope: ["standard/"] }), { statePath });
  const escaped = recordAttempt("scope-stop", { attemptKey: "s1", touchedPaths: ["src/platform/core/src/lib.rs"] }, { statePath });
  assert.equal(escaped.ok, false);
  assert.equal(escaped.exitCode, 3);
  assert.equal(escaped.iteration.status, "stopped-authority");
});

test("supports deletion and no-changes-needed outcomes while rejecting open defects, weakening, and self-approval", (t) => {
  const { statePath } = makeTempState(t);

  // Right to close with no code changes when audit proves no open defect
  startIteration(makeSpec({ taskId: "audit-clean" }), { statePath });
  const openDefectRefused = finishIteration(
    "audit-clean",
    { outcome: "no-changes-needed", openDefect: true, evidence: "Defect open" },
    { statePath },
  );
  assert.equal(openDefectRefused.ok, false);
  assert.equal(openDefectRefused.exitCode, 2);

  const cleanAudit = finishIteration(
    "audit-clean",
    { outcome: "no-changes-needed", openDefect: false, evidence: "No duplicates or defects found" },
    { statePath },
  );
  assert.equal(cleanAudit.ok, true);
  assert.equal(cleanAudit.iteration.deliveryStage, "ready-for-review");
  assert.equal(gateIteration("audit-clean", { statePath }).ok, true);

  // Right to delete obsolete code/tests with preserved guarantees
  startIteration(makeSpec({ taskId: "delete-redundant", scope: ["*"] }), { statePath });
  // H-4: cannot finish deleted/delivered with zero attempts
  const zeroAttempts = finishIteration(
    "delete-redundant",
    {
      outcome: "deleted",
      evidence: "Duplicate removed",
      checksPassed: true,
      guaranteesPreserved: true,
      removedItems: ["standard/redundant.mjs"],
    },
    { statePath },
  );
  assert.equal(zeroAttempts.ok, false);
  assert.equal(zeroAttempts.exitCode, 2);

  assert.equal(recordAttempt("delete-redundant", { attemptKey: "del-ok", command: "test", checkPassed: true }, { statePath }).ok, true);

  const selfAccepted = finishIteration(
    "delete-redundant",
    {
      outcome: "deleted",
      deliveryStage: "accepted",
      evidence: "Duplicate removed",
      checksPassed: true,
      guaranteesPreserved: true,
      removedItems: ["standard/redundant.mjs"],
    },
    { statePath },
  );
  assert.equal(selfAccepted.ok, false);
  assert.equal(selfAccepted.exitCode, 2);

  const weakened = finishIteration(
    "delete-redundant",
    {
      outcome: "deleted",
      weakenedChecks: true,
      evidence: "Duplicate removed",
      checksPassed: true,
      guaranteesPreserved: true,
      removedItems: ["standard/redundant.mjs"],
    },
    { statePath },
  );
  assert.equal(weakened.ok, false);
  assert.equal(weakened.exitCode, 2);

  const deletedOk = finishIteration(
    "delete-redundant",
    {
      outcome: "deleted",
      evidence: "Duplicate removed, coverage preserved (151/151 PASS)",
      checksPassed: true,
      guaranteesPreserved: true,
      removedItems: ["standard/redundant.mjs"],
    },
    { statePath },
  );
  assert.equal(deletedOk.ok, true);
  // M-4: removedItems touching standard/* ALWAYS requires independent review even with scope ["*"]
  assert.equal(deletedOk.iteration.finishDetails.requiresIndependentReview, true);
  assert.equal(gateIteration("delete-redundant", { statePath }).ok, true);
  // H-4: cannot overwrite an already finished iteration
  assert.equal(finishIteration("delete-redundant", { outcome: "no-changes-needed", evidence: "overwrite" }, { statePath }).ok, false);
});

test("Helium regressions (H-2, H-3, H-4, M-3..M-6, L-6): stopped cannot finish, .. scope blocked, progress/oscillation/NaN/policy hardened", (t) => {
  const { statePath } = makeTempState(t);

  // H-2: 1st green check without numeric metric counts as progress; distinct green commands do not false-stop
  startIteration(makeSpec({ taskId: "green-seq", baseline: { repro: "fails before fix" } }), { statePath });
  const g1 = recordAttempt("green-seq", { attemptKey: "g1", command: "check canon", checkPassed: true }, { statePath });
  assert.equal(g1.ok, true);
  assert.equal(g1.iteration.attempts[0].improved, true);
  assert.equal(g1.iteration.consecutiveNoProgress, 0);
  const g2 = recordAttempt("green-seq", { attemptKey: "g2", command: "check packages", checkPassed: true }, { statePath });
  assert.equal(g2.ok, true);
  assert.equal(g2.iteration.status, "active");

  // H-3 + H-4: `standard/../src/...` traversal triggers stopped-authority AND stopped-* CANNOT be finished or pass gate
  startIteration(makeSpec({ taskId: "dotdot-esc", scope: ["standard/"] }), { statePath });
  const esc = recordAttempt("dotdot-esc", { attemptKey: "d1", touchedPaths: ["standard/../src/platform/core/src/lib.rs"] }, { statePath });
  assert.equal(esc.ok, false);
  assert.equal(esc.exitCode, 3);
  assert.equal(esc.iteration.status, "stopped-authority");
  const finStopped = finishIteration("dotdot-esc", {
    outcome: "delivered", evidence: "tried bypass", beforeAfter: "1->0", checksPassed: true, controlsVerified: true,
  }, { statePath });
  assert.equal(finStopped.ok, false);
  assert.equal(finStopped.exitCode, 2);
  assert.equal(gateIteration("dotdot-esc", { statePath }).ok, false);

  // M-3: failure oscillation A -> B -> A does not reset no-progress forever
  startIteration(makeSpec({ taskId: "osc", budget: { maxAttempts: 6, maxMinutes: 30, maxCommandRuns: 10, maxNoProgress: 2 } }), { statePath });
  assert.equal(recordAttempt("osc", { attemptKey: "o1", checkPassed: false, failureFingerprint: "err-A" }, { statePath }).ok, true);
  assert.equal(recordAttempt("osc", { attemptKey: "o2", checkPassed: false, failureFingerprint: "err-B" }, { statePath }).ok, true);
  assert.equal(recordAttempt("osc", { attemptKey: "o3", checkPassed: false, failureFingerprint: "err-A" }, { statePath }).ok, true);
  const o4 = recordAttempt("osc", { attemptKey: "o4", checkPassed: false, failureFingerprint: "err-B" }, { statePath });
  assert.equal(o4.ok, false);
  assert.equal(o4.exitCode, 3);
  assert.equal(o4.iteration.status, "stopped-no-progress");

  // M-5: switching rootCause on the same taskId cannot downgrade analyze-with-history policy
  startIteration(makeSpec({ taskId: "rc-1", rootCause: { cause: "bug-x", context: "ctx", eventKey: "ev1" } }), { statePath });
  const rc2 = startIteration(makeSpec({ taskId: "rc-2", rootCause: { cause: "bug-x", context: "ctx", eventKey: "ev2" } }), { statePath });
  assert.equal(rc2.iteration.policy, "analyze-with-history");
  const rc2Switch = startIteration(makeSpec({ taskId: "rc-2", rootCause: { cause: "bug-y", context: "ctx", eventKey: "ev3" } }), { statePath });
  assert.equal(rc2Switch.iteration.policy, "analyze-with-history");

  // M-6: NaN metricValue and negative durationMinutes are rejected (exit 2) without mutating history
  startIteration(makeSpec({ taskId: "nan-guard" }), { statePath });
  assert.equal(recordAttempt("nan-guard", { attemptKey: "n1", metricValue: Number.NaN }, { statePath }).exitCode, 2);
  assert.equal(recordAttempt("nan-guard", { attemptKey: "n2", durationMinutes: -5 }, { statePath }).exitCode, 2);
  assert.equal(loadIterationState(statePath).iterations["nan-guard"].attemptsUsed, 0);

  // L-6: review/gate without taskId return syntax exitCode 1
  assert.equal(runIterationCli(["review", "--state", statePath]), 1);
  assert.equal(runIterationCli(["gate", "--state", statePath]), 1);
});

test("Helium H-1 & M-7 regressions: gitTreeSnapshot hashes dirty content, rename sources, Cyrillic paths, and feature.mjs checks scope", (t) => {
  const { dir, statePath } = makeTempState(t);
  const repo = join(dir, "repo");
  mkdirSync(join(repo, "scoped"), { recursive: true });
  mkdirSync(join(repo, "outside"), { recursive: true });
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: repo, encoding: "utf8" });
  git("init", "-q");
  writeFileSync(join(repo, "scoped/a.txt"), "v1\n");
  writeFileSync(join(repo, "outside/x.txt"), "orig\n");
  git("add", "-A");
  git("commit", "-q", "-m", "base");
  const baseSha = git("rev-parse", "HEAD").trim();

  // Dirty tracked file v2 vs v3 MUST produce distinct fingerprints
  writeFileSync(join(repo, "scoped/a.txt"), "v2\n");
  const snap2 = collectGitTreeSnapshot({ root: repo, base: baseSha });
  writeFileSync(join(repo, "scoped/a.txt"), "v3\n");
  const snap3 = collectGitTreeSnapshot({ root: repo, base: baseSha });
  assert.equal(snap2.ok, true);
  assert.notEqual(snap2.treeFingerprint, snap3.treeFingerprint);

  // Non-ASCII untracked file is NOT octal-escaped and passes scope check
  writeFileSync(join(repo, "scoped/résumé.md"), "text\n");
  const snapUnicode = collectGitTreeSnapshot({ root: repo, base: baseSha });
  assert.ok(snapUnicode.touchedPaths.includes("scoped/résumé.md"), `got: ${JSON.stringify(snapUnicode.touchedPaths)}`);

  // Rename from outside/x.txt -> scoped/x.txt captures BOTH paths so scope catches outside/x.txt
  git("mv", "outside/x.txt", "scoped/x.txt");
  const snapMv = collectGitTreeSnapshot({ root: repo, base: baseSha });
  assert.ok(snapMv.touchedPaths.includes("outside/x.txt"), `missing rename source: ${JSON.stringify(snapMv.touchedPaths)}`);
  assert.ok(snapMv.touchedPaths.includes("scoped/x.txt"));

  // Non-git folder returns ok:false and treeFingerprint:null (never deduplicates forever)
  const nonGit = join(dir, "nogit");
  mkdirSync(nonGit, { recursive: true });
  const snapNoGit = collectGitTreeSnapshot({ root: nonGit });
  assert.equal(snapNoGit.ok, false);
  assert.equal(snapNoGit.treeFingerprint, null);

  // M-7: feature.mjs add enforces scope before creating slice files
  startIteration(makeSpec({ taskId: "feat-scope", scope: ["decisions/"] }), { statePath });
  const outScopeFeature = spawnSync(
    process.execPath,
    ["standard/feature.mjs", "--iteration", "feat-scope", "add", "shared/never-created-scope"],
    { cwd: REPO_ROOT, env: { ...process.env, HORNHOOF_ITERATION_STATE: statePath }, encoding: "utf8" },
  );
  assert.equal(outScopeFeature.status, 3);
  assert.equal(loadIterationState(statePath).iterations["feat-scope"].status, "stopped-authority");
});

test("real CLI integration: check.mjs and feature.mjs automatically enforce and record active iterations", (t) => {
  const { dir, statePath } = makeTempState(t);
  const specFile = join(dir, "spec.json");
  writeFileSync(specFile, JSON.stringify(makeSpec({ taskId: "cli-real", scope: ["*"] }), null, 2));

  const env = { ...process.env, HORNHOOF_ITERATION_STATE: statePath };
  const startRun = spawnSync(process.execPath, ["standard/check.mjs", "iteration", "start", "--spec", specFile], {
    cwd: REPO_ROOT,
    env,
    encoding: "utf8",
  });
  assert.equal(startRun.status, 0, startRun.stderr);

  // Running real `check.mjs canon` with active HORNHOOF_ITERATION records attempt automatically
  const firstCheck = spawnSync(process.execPath, ["standard/check.mjs", "canon"], {
    cwd: REPO_ROOT,
    env: { ...env, HORNHOOF_ITERATION: "cli-real" },
    encoding: "utf8",
  });
  assert.equal(firstCheck.status, 0, firstCheck.stderr);
  assert.equal(loadIterationState(statePath).iterations["cli-real"].commandRuns, 1);

  // Re-running the exact same check on unchanged git tree is deduplicated (1); outside git it fails closed without dedup (2)
  const inGit = spawnSync("git", ["rev-parse", "--is-inside-work-tree"], { cwd: REPO_ROOT, encoding: "utf8" }).status === 0;
  const secondCheck = spawnSync(process.execPath, ["standard/check.mjs", "canon"], {
    cwd: REPO_ROOT,
    env: { ...env, HORNHOOF_ITERATION: "cli-real" },
    encoding: "utf8",
  });
  assert.equal(secondCheck.status, 0, secondCheck.stderr);
  assert.equal(loadIterationState(statePath).iterations["cli-real"].commandRuns, inGit ? 1 : 2);

  // Escalated iteration blocks both check.mjs and feature.mjs add
  for (let i = 1; i <= 3; i++) {
    startIteration(
      makeSpec({ taskId: `esc-${i}`, rootCause: { cause: "same-bug", context: "check-cli", eventKey: `e-${i}` } }),
      { statePath },
    );
  }
  const blockedCheck = spawnSync(process.execPath, ["standard/check.mjs", "canon"], {
    cwd: REPO_ROOT,
    env: { ...env, HORNHOOF_ITERATION: "esc-3" },
    encoding: "utf8",
  });
  assert.equal(blockedCheck.status, 2);
  assert.match(blockedCheck.stderr, /review|escalated|blocked/i);

  const blockedFeature = spawnSync(process.execPath, ["standard/feature.mjs", "add", "shared/never-created"], {
    cwd: REPO_ROOT,
    env: { ...env, HORNHOOF_ITERATION: "esc-3" },
    encoding: "utf8",
  });
  assert.equal(blockedFeature.status, 2);
  assert.match(blockedFeature.stderr, /review|blocked/i);

  // Missing value for --iteration (or action name after --iteration) fails closed in both check.mjs and feature.mjs
  assert.equal(spawnSync(process.execPath, ["standard/check.mjs", "--iteration"], { cwd: REPO_ROOT, encoding: "utf8" }).status, 1);
  assert.equal(spawnSync(process.execPath, ["standard/feature.mjs", "--iteration"], { cwd: REPO_ROOT, encoding: "utf8" }).status, 1);
  assert.equal(spawnSync(process.execPath, ["standard/feature.mjs", "--iteration", "add", "shared/x"], { cwd: REPO_ROOT, encoding: "utf8" }).status, 1);

  // NEW-FC-1: invalid scope paths (.. or absolute) are rejected at start (never silently filtered to [])
  const badScope = startIteration(makeSpec({ taskId: "bad-scope", scope: ["../outside/", "/abs/path"] }), { statePath });
  assert.equal(badScope.ok, false);
  assert.equal(badScope.exitCode, 2);

  // NEW-FC-2: non-verification scaffolding attempt does NOT satisfy delivered checkPassed requirement
  startIteration(makeSpec({ taskId: "scaffold-only" }), { statePath });
  recordAttempt("scaffold-only", { attemptKey: "sc1", command: "feature add", checkPassed: false, countsAsVerification: false, progressImproved: true }, { statePath });
  const finishNoVerify = finishIteration("scaffold-only", {
    outcome: "delivered", evidence: "created only", beforeAfter: "0->1", checksPassed: true, controlsVerified: true,
  }, { statePath });
  assert.equal(finishNoVerify.ok, false);

  // NEW-FC-3: passing check on last allowed attempt (budget.maxAttempts = 1 -> stopped-budget) STILL allows finishIteration
  startIteration(makeSpec({ taskId: "last-green", budget: { maxAttempts: 1, maxMinutes: 10, maxCommandRuns: 5 } }), { statePath });
  const lastRec = recordAttempt("last-green", { attemptKey: "lg1", command: "check canon", checkPassed: true }, { statePath });
  assert.equal(lastRec.iteration.status, "stopped-budget");
  const lastFin = finishIteration("last-green", {
    outcome: "delivered", evidence: "passed on final attempt", beforeAfter: "fail->pass", checksPassed: true, controlsVerified: true,
  }, { statePath });
  assert.equal(lastFin.ok, true);
  assert.equal(gateIteration("last-green", { statePath }).ok, true);

  // NEW-FC-4: re-running startIteration on a stopped-authority task keeps non-zero exitCode 3
  startIteration(makeSpec({ taskId: "restart-stopped", scope: ["standard/"] }), { statePath });
  recordAttempt("restart-stopped", { attemptKey: "rs1", touchedPaths: ["decisions/x.md"] }, { statePath });
  const reStart = startIteration(makeSpec({ taskId: "restart-stopped", scope: ["standard/"] }), { statePath });
  assert.equal(reStart.ok, false);
  assert.equal(reStart.exitCode, 3);

  // NEW-FC-5: clearing one escalated root cause keeps status escalated-review while a 2nd root cause remains escalated
  for (let i = 1; i <= 3; i++) {
    startIteration(makeSpec({ taskId: `dual-a-${i}`, author: "dev1", rootCause: { cause: "c-a", context: "ctx", eventKey: `da-${i}` } }), { statePath });
    startIteration(makeSpec({ taskId: `dual-b-${i}`, author: "dev1", rootCause: { cause: "c-b", context: "ctx", eventKey: `db-${i}` } }), { statePath });
  }
  const dual = startIteration(makeSpec({ taskId: "dual-a-3", author: "dev1", rootCause: { cause: "c-b", context: "ctx", eventKey: "db-3" } }), { statePath });
  assert.equal(dual.iteration.status, "escalated-review");
  const firstClear = recordBlockReview("dual-a-3", { reviewer: "lisa", decision: "fixed c-a", statePath });
  assert.equal(firstClear.ok, false);
  assert.equal(firstClear.iteration.status, "escalated-review");
  const secondClear = recordBlockReview("dual-a-3", { reviewer: "lisa", decision: "fixed c-b", statePath });
  assert.equal(secondClear.ok, true);
  assert.equal(secondClear.iteration.status, "active");

  // L-9: truly concurrent subprocess writes under file lock preserve every distinct attempt
  startIteration(makeSpec({ taskId: "lock-race", budget: { maxAttempts: 10, maxMinutes: 30, maxCommandRuns: 20, maxNoProgress: 10 } }), { statePath });
  const workers = Array.from({ length: 4 }, (_, idx) => new Promise((done, fail) => {
    const child = spawn(
      process.execPath,
      ["standard/iterations.mjs", "record", "lock-race", "--state", statePath, "--attempt-key", `w-${idx}`, "--command", `cmd-${idx}`, "--passed", "true"],
      { cwd: REPO_ROOT, stdio: ["ignore", "pipe", "pipe"] },
    );
    let stderr = "";
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.once("error", fail);
    child.once("close", (code) => (code === 0 ? done() : fail(new Error(`worker ${idx} exit ${code}: ${stderr}`))));
  }));
  return Promise.all(workers).then(() => {
    assert.equal(loadIterationState(statePath).iterations["lock-race"].attemptsUsed, 4);
  });
});

test("P4-2: repeated startIteration cannot clobber finished iterations or widen budget/scope", (t) => {
  const { statePath } = makeTempState(t);

  // 1. Finished iteration cannot be reopened via repeated startIteration and preserves finishDetails
  startIteration(makeSpec({ taskId: "done-task" }), { statePath });
  assert.equal(
    recordAttempt("done-task", { attemptKey: "d1", command: "test", checkPassed: true }, { statePath }).ok,
    true,
  );
  const fin = finishIteration(
    "done-task",
    {
      outcome: "delivered",
      evidence: "all checks green",
      beforeAfter: "fail->pass",
      checksPassed: true,
      controlsVerified: true,
    },
    { statePath },
  );
  assert.equal(fin.ok, true);
  const savedFinish = structuredClone(loadIterationState(statePath).iterations["done-task"].finishDetails);

  const reopen = startIteration(makeSpec({ taskId: "done-task", title: "overwrite attempt" }), { statePath });
  assert.equal(reopen.ok, false);
  assert.equal(reopen.exitCode, 2);
  const afterReopen = loadIterationState(statePath).iterations["done-task"];
  assert.equal(afterReopen.status, "finished");
  assert.deepEqual(afterReopen.finishDetails, savedFinish);
  assert.equal(gateIteration("done-task", { statePath }).ok, true);

  // 2. Active iteration rejects widening ANY budget field or scope without mutating saved record
  const origBudget = { maxAttempts: 2, maxMinutes: 15, maxCommandRuns: 5, maxNoProgress: 2 };
  startIteration(makeSpec({ taskId: "bounded-active", scope: ["standard/"], budget: origBudget }), { statePath });

  for (const [field, bigger] of [
    ["maxAttempts", 3],
    ["maxMinutes", 20],
    ["maxCommandRuns", 6],
    ["maxNoProgress", 3],
  ]) {
    const res = startIteration(
      makeSpec({ taskId: "bounded-active", scope: ["standard/"], budget: { ...origBudget, [field]: bigger } }),
      { statePath },
    );
    assert.equal(res.ok, false, `widening ${field} must be rejected`);
    assert.equal(res.exitCode, 2);
    assert.deepEqual(loadIterationState(statePath).iterations["bounded-active"].budget, origBudget);
  }

  for (const widerScope of [["*"], ["."], ["src/"], ["standard/", "src/"]]) {
    const res = startIteration(
      makeSpec({ taskId: "bounded-active", scope: widerScope, budget: origBudget }),
      { statePath },
    );
    assert.equal(res.ok, false, `widening scope to ${JSON.stringify(widerScope)} must be rejected`);
    assert.equal(res.exitCode, 2);
    assert.deepEqual(loadIterationState(statePath).iterations["bounded-active"].scope, ["standard/"]);
    assert.equal(loadIterationState(statePath).iterations["bounded-active"].status, "active");
  }

  // Narrowing budget/scope on an active task remains allowed
  const narrowed = startIteration(
    makeSpec({
      taskId: "bounded-active",
      scope: ["standard/iterations.mjs"],
      budget: { maxAttempts: 2, maxMinutes: 10, maxCommandRuns: 4, maxNoProgress: 1 },
    }),
    { statePath },
  );
  assert.equal(narrowed.ok, true);
  assert.deepEqual(narrowed.iteration.scope, ["standard/iterations.mjs"]);

  // 3. stopped-budget iteration also rejects budget/scope widening without mutating status or budget
  startIteration(makeSpec({ taskId: "stopped-task", scope: ["standard/"], budget: { maxAttempts: 1, maxMinutes: 5, maxCommandRuns: 2, maxNoProgress: 1 } }), { statePath });
  const hitBudget = recordAttempt("stopped-task", { attemptKey: "sb1", checkPassed: false, failureFingerprint: "boom" }, { statePath });
  assert.equal(hitBudget.iteration.status, "stopped-budget");
  const widenStopped = startIteration(
    makeSpec({ taskId: "stopped-task", scope: ["standard/"], budget: { maxAttempts: 5, maxMinutes: 5, maxCommandRuns: 2, maxNoProgress: 1 } }),
    { statePath },
  );
  assert.equal(widenStopped.ok, false);
  assert.equal(widenStopped.exitCode, 2);
  const stoppedAfter = loadIterationState(statePath).iterations["stopped-task"];
  assert.equal(stoppedAfter.status, "stopped-budget");
  assert.equal(stoppedAfter.budget.maxAttempts, 1);
});
