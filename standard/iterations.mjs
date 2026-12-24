import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, existsSync, lstatSync, mkdirSync, openSync, readFileSync, realpathSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname, join, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const ITERATION_STATE_VERSION = 1;
export const DEFAULT_STATE_REL = ".history/iterations.json";
export const VALID_OUTCOMES = Object.freeze(["delivered", "deleted", "no-changes-needed"]);

const POLICY_RANK = Object.freeze({
  "post-review-redesign": 0,
  "repro-and-verify": 1,
  "analyze-with-history": 2,
  "block-review-required": 3,
});

const nonEmpty = (v) => typeof v === "string" && v.trim().length > 0;
const norm = (v) => String(v ?? "").trim().toLowerCase().replace(/\s+/g, " ");
const isTrue = (v) => v === true || v === "true";

export function normalizeRelPath(value) {
  const raw = String(value ?? "").trim().replace(/\\/g, "/");
  if (!raw || raw.startsWith("/") || /^[A-Za-z]:\//.test(raw)) return null;
  const trailing = raw.endsWith("/");
  const clean = posix.normalize(raw).replace(/^\.\//, "");
  if (!clean || clean === ".." || clean.startsWith("../")) return null;
  return trailing && clean !== "." && !clean.endsWith("/") ? `${clean}/` : clean;
}

export function defaultStatePath(root = ".") {
  return process.env.HORNHOOF_ITERATION_STATE
    ? resolve(process.env.HORNHOOF_ITERATION_STATE)
    : join(resolve(root), DEFAULT_STATE_REL);
}

export function loadIterationState(statePath = defaultStatePath()) {
  if (!existsSync(statePath)) return { version: ITERATION_STATE_VERSION, iterations: {}, rootCauses: {} };
  const parsed = JSON.parse(readFileSync(statePath, "utf8"));
  if (!parsed || parsed.version !== ITERATION_STATE_VERSION) {
    throw new Error(`Неподдерживаемый формат состояния итераций: ${statePath}`);
  }
  return {
    version: ITERATION_STATE_VERSION,
    iterations: parsed.iterations ?? {},
    rootCauses: parsed.rootCauses ?? {},
  };
}

export function saveIterationState(state, statePath = defaultStatePath()) {
  mkdirSync(dirname(statePath), { recursive: true });
  const tmp = `${statePath}.${process.pid}.${Date.now()}.${Math.random().toString(16).slice(2, 8)}.tmp`;
  writeFileSync(tmp, `${JSON.stringify(state, null, 2)}\n`);
  renameSync(tmp, statePath);
}

const SLEEP_BUF = new Int32Array(new SharedArrayBuffer(4));
const sleepMs = (ms) => { Atomics.wait(SLEEP_BUF, 0, 0, ms); };

function withStateLock(statePath, fn) {
  mkdirSync(dirname(statePath), { recursive: true });
  const lockPath = `${statePath}.lock`;
  const deadline = Date.now() + 3000;
  let fd = null;
  while (fd === null) {
    try {
      fd = openSync(lockPath, "wx");
      writeFileSync(fd, `${process.pid}\n`);
    } catch (error) {
      if (error?.code !== "EEXIST") throw error;
      try {
        if (Date.now() - statSync(lockPath).mtimeMs > 15_000) unlinkSync(lockPath);
      } catch { /* another process released or replaced lock */ }
      if (Date.now() >= deadline) throw new Error(`Не удалось получить блокировку состояния итераций: ${lockPath}`);
      sleepMs(10);
    }
  }
  try {
    return fn();
  } finally {
    try { closeSync(fd); } catch { /* ignore */ }
    try { unlinkSync(lockPath); } catch { /* ignore */ }
  }
}

export function canonicalRootCauseKey(rootCause) {
  if (!rootCause) return null;
  const cause = norm(rootCause.cause);
  const context = norm(rootCause.context);
  if (!cause || !context) throw new Error("rootCause обязан задавать непустые cause и context (не одно имя файла)");
  return `${cause}::${context}`;
}

function validateBudget(budget) {
  const ok = budget && Number.isInteger(budget.maxAttempts) && budget.maxAttempts >= 1 &&
    Number.isFinite(budget.maxMinutes) && budget.maxMinutes > 0 &&
    Number.isInteger(budget.maxCommandRuns) && budget.maxCommandRuns >= 1;
  return ok ? [] : ["Поле budget должно задавать maxAttempts (>=1), конечное maxMinutes (>0) и maxCommandRuns (>=1)"];
}

export function validateStartSpec(spec) {
  if (!spec || typeof spec !== "object") return ["Спецификация итерации должна быть JSON-объектом"];
  const required = ["taskId", "goal", "base", "expectedOutcome", "allowedRisk", "stopCondition"];
  const errors = required.filter((f) => !nonEmpty(spec[f])).map((f) => `Отсутствует обязательное поле: ${f}`);
  const b = spec.baseline;
  const hasBaseline = b && (nonEmpty(b.repro) || (nonEmpty(b.metric) && Number.isFinite(b.value)));
  if (!hasBaseline) errors.push("Отсутствует baseline: нужен конечный замер (metric + value) или воспроизводимый дефект (repro)");
  if (!Array.isArray(spec.scope) || !spec.scope.length || !spec.scope.every(nonEmpty)) {
    errors.push("Поле scope должно быть непустым массивом путей или областей");
  } else {
    const invalidScope = spec.scope.filter((entry) => entry !== "*" && entry !== "." && normalizeRelPath(entry) === null);
    if (invalidScope.length) {
      errors.push(`Недопустимые пути в scope (запрещены абсолютные и «..»): ${invalidScope.join(", ")}`);
    }
  }
  errors.push(...validateBudget(spec.budget));
  if (spec.rootCause) {
    try { canonicalRootCauseKey(spec.rootCause); } catch (error) { errors.push(error.message); }
  }
  return errors;
}

function maxPolicy(prev, next) {
  if (!prev) return next;
  return (POLICY_RANK[next] ?? 0) >= (POLICY_RANK[prev] ?? 0) ? next : prev;
}

function allRootCauseKeys(it) {
  const keys = Array.isArray(it.rootCauseKeys) ? [...it.rootCauseKeys] : [];
  if (it.rootCauseKey && !keys.includes(it.rootCauseKey)) keys.push(it.rootCauseKey);
  return keys;
}

function findEscalatedRootCause(state, it) {
  return allRootCauseKeys(it).find((key) => state.rootCauses[key]?.escalated) ?? null;
}

function registerRootCause(state, { rootCause, taskId, author, eventKey, decisionRef = null, now }) {
  const key = canonicalRootCauseKey(rootCause);
  if (!key) return { key: null, count: 0, escalated: false, policy: "repro-and-verify", deduplicated: false };
  const rec = state.rootCauses[key] ?? {
    cause: norm(rootCause.cause),
    context: norm(rootCause.context),
    occurrences: [],
    escalated: false,
    reviewDecision: null,
  };
  const resolvedKey = nonEmpty(eventKey) ? eventKey.trim() : `${taskId}@${now.slice(0, 10)}`;
  const seen = rec.occurrences.some((entry) => entry.eventKey === resolvedKey);
  if (!seen) rec.occurrences.push({ eventKey: resolvedKey, taskId, author: author || "unknown", at: now, decisionRef });
  const cleared = rec.reviewDecision?.clearedUpToCount ?? 0;
  const count = Math.max(0, rec.occurrences.length - cleared);
  if (count >= 3) rec.escalated = true;
  const policy = count >= 3 ? "block-review-required"
    : count === 2 ? "analyze-with-history"
      : cleared > 0 ? "post-review-redesign" : "repro-and-verify";
  state.rootCauses[key] = rec;
  return { key, count, totalCount: rec.occurrences.length, escalated: rec.escalated, policy, deduplicated: seen };
}

export function pathWithinScope(relPath, scope) {
  const target = normalizeRelPath(relPath);
  if (!target) return false;
  return scope.some((prefix) => {
    if (prefix === "*" || prefix === ".") return true;
    const clean = normalizeRelPath(prefix);
    if (!clean) return false;
    return clean.endsWith("/") ? target.startsWith(clean) : target === clean || target.startsWith(`${clean}/`);
  });
}

function resolveStartOutcome(spec, existing, rcResult) {
  if (spec.requiresOwnerDecision) {
    return {
      status: "needs-owner",
      exitCode: 3,
      stopReason: spec.ownerQuestion || "Требуется уточнение владельца по правам, данным или поведению до реализации",
      nextSafeStep: "Зафиксировать вопрос в NEED и переключиться на следующую независимую задачу из очереди",
    };
  }
  if (rcResult.escalated) {
    return {
      status: "escalated-review",
      exitCode: 2,
      stopReason: `3-й повтор первопричины «${rcResult.key}» (${rcResult.count} случаев): точечная заплатка запрещена до независимого пересмотра блока`,
      nextSafeStep: "Остановить локальные правки, инициировать независимый пересмотр блока (iteration review) и взять другую задачу",
    };
  }
  const existingStatus = existing?.status ?? "active";
  const existingExit = existingStatus === "escalated-review"
    ? 2
    : (existingStatus === "needs-owner" || existingStatus.startsWith("stopped-")) ? 3 : 0;
  return {
    status: existingStatus,
    exitCode: existingExit,
    stopReason: existing?.stopReason ?? null,
    nextSafeStep: existing?.nextSafeStep ?? null,
  };
}

function isScopeCovered(entry, allowedScope) {
  if (allowedScope.includes("*") || allowedScope.includes(".")) return true;
  if (entry === "*" || entry === ".") return false;
  return pathWithinScope(entry, allowedScope);
}

function validateRestartLimits(taskId, existing, nextBudget, nextScope) {
  if (existing.status === "finished") {
    return [`Итерация «${taskId}» уже завершена (${existing.outcome}); повторный start запрещён`];
  }
  const errors = [];
  for (const field of ["maxAttempts", "maxMinutes", "maxCommandRuns", "maxNoProgress"]) {
    const prev = existing.budget?.[field];
    if (Number.isFinite(prev) && nextBudget[field] > prev) {
      errors.push(`Нельзя расширить бюджет итерации «${taskId}»: ${field} (${prev} -> ${nextBudget[field]})`);
    }
  }
  const wider = nextScope.filter((entry) => !isScopeCovered(entry, existing.scope ?? []));
  if (wider.length) {
    errors.push(`Нельзя расширить область (scope) итерации «${taskId}»: ${wider.join(", ")}`);
  }
  return errors;
}

export function startIteration(spec, { statePath = defaultStatePath(), now = new Date().toISOString() } = {}) {
  const errors = validateStartSpec(spec);
  if (errors.length) return { ok: false, exitCode: 2, errors };
  return withStateLock(statePath, () => {
    const state = loadIterationState(statePath);
    const existing = state.iterations[spec.taskId];
    const maxNoProgress = Number.isInteger(spec.budget.maxNoProgress) && spec.budget.maxNoProgress >= 1 ? spec.budget.maxNoProgress : 2;
    const nextBudget = { maxAttempts: spec.budget.maxAttempts, maxMinutes: spec.budget.maxMinutes, maxCommandRuns: spec.budget.maxCommandRuns, maxNoProgress };
    const normalizedScope = spec.scope.map((entry) => (entry === "*" || entry === "." ? entry : normalizeRelPath(entry))).filter(Boolean);
    if (existing) {
      const limitErrors = validateRestartLimits(spec.taskId, existing, nextBudget, normalizedScope);
      if (limitErrors.length) return { ok: false, exitCode: 2, errors: limitErrors, iteration: existing };
    }
    const author = nonEmpty(spec.author) ? spec.author.trim() : existing?.author ?? "unknown";
    const rcResult = spec.rootCause
      ? registerRootCause(state, {
        rootCause: spec.rootCause,
        taskId: spec.taskId,
        author,
        eventKey: spec.rootCause.eventKey || `${spec.taskId}@${spec.base}`,
        decisionRef: spec.priorDecisionRef ?? null,
        now,
      })
      : { key: null, count: 0, escalated: false, policy: "repro-and-verify" };
    const outcome = resolveStartOutcome(spec, existing, rcResult);
    const rcKeys = existing ? allRootCauseKeys(existing) : [];
    if (rcResult.key && !rcKeys.includes(rcResult.key)) rcKeys.push(rcResult.key);
    const effectivePolicy = maxPolicy(existing?.policy, rcResult.policy);

    const iteration = {
      taskId: spec.taskId,
      title: spec.title || existing?.title || spec.goal,
      author,
      goal: spec.goal,
      base: spec.base,
      baseline: spec.baseline,
      expectedOutcome: spec.expectedOutcome,
      allowedRisk: spec.allowedRisk,
      scope: normalizedScope,
      budget: nextBudget,
      stopCondition: spec.stopCondition,
      rootCauseKey: rcResult.key ?? existing?.rootCauseKey ?? null,
      rootCauseKeys: rcKeys,
      status: outcome.status,
      deliveryStage: existing?.deliveryStage ?? "in-progress",
      policy: effectivePolicy,
      attemptsUsed: existing?.attemptsUsed ?? 0,
      commandRuns: existing?.commandRuns ?? 0,
      elapsedMinutes: existing?.elapsedMinutes ?? 0,
      consecutiveNoProgress: existing?.consecutiveNoProgress ?? 0,
      lastMetricValue: existing?.lastMetricValue ?? (Number.isFinite(spec.baseline.value) ? spec.baseline.value : null),
      metricDirection: spec.baseline.direction === "higher-is-better" ? "higher-is-better" : "lower-is-better",
      lastFailureFingerprint: existing?.lastFailureFingerprint ?? null,
      seenFailureFingerprints: existing?.seenFailureFingerprints ?? [],
      passedCommands: existing?.passedCommands ?? [],
      attemptKeys: existing?.attemptKeys ?? [],
      attempts: existing?.attempts ?? [],
      outcome: existing?.outcome ?? null,
      ...(existing?.finishDetails ? { finishDetails: existing.finishDetails } : {}),
      stopReason: outcome.stopReason,
      nextSafeStep: outcome.nextSafeStep,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };
    state.iterations[spec.taskId] = iteration;
    saveIterationState(state, statePath);
    return { ok: outcome.exitCode === 0, exitCode: outcome.exitCode, iteration, rootCause: rcResult, errors: outcome.exitCode === 0 ? [] : [outcome.stopReason] };
  });
}

function budgetExhausted(it) {
  return it.attemptsUsed >= it.budget.maxAttempts || it.elapsedMinutes >= it.budget.maxMinutes || it.commandRuns >= it.budget.maxCommandRuns;
}

export function assertIterationRunnable(taskId, { statePath = defaultStatePath() } = {}) {
  const state = loadIterationState(statePath);
  const it = state.iterations[taskId];
  if (!it) return { ok: false, exitCode: 2, reason: `Итерация «${taskId}» не зарегистрирована (выполните iteration start)` };
  const escalatedKey = findEscalatedRootCause(state, it);
  if (escalatedKey) {
    return { ok: false, exitCode: 2, reason: `Итерация «${taskId}» заблокирована: первопричина «${escalatedKey}» на пересмотре (3-й повтор)`, iteration: it };
  }
  if (it.status === "escalated-review") return { ok: false, exitCode: 2, reason: it.stopReason || "Требуется независимый пересмотр блока", iteration: it };
  if (it.status === "needs-owner" || it.status.startsWith("stopped-")) return { ok: false, exitCode: 3, reason: `${it.status}: ${it.stopReason}`, iteration: it };
  if (it.status === "finished") return { ok: false, exitCode: 2, reason: `Итерация «${taskId}» уже завершена (${it.outcome})`, iteration: it };
  if (budgetExhausted(it)) return { ok: false, exitCode: 3, reason: `Бюджет итерации «${taskId}» исчерпан`, iteration: it };
  return { ok: true, exitCode: 0, iteration: it };
}

function validateAttemptInputs(entry) {
  const errors = [];
  if (entry.metricValue !== undefined && !Number.isFinite(entry.metricValue)) {
    errors.push(`Недопустимое значение metricValue (${entry.metricValue}): требуется конечное число`);
  }
  if (entry.durationMinutes !== undefined && (!Number.isFinite(entry.durationMinutes) || entry.durationMinutes < 0)) {
    errors.push(`Недопустимое значение durationMinutes (${entry.durationMinutes}): требуется конечное число >= 0`);
  }
  return errors;
}

function evaluateProgress(it, entry) {
  if (entry.goalMet === true || entry.progressImproved === true) return true;
  if (Number.isFinite(entry.metricValue) && Number.isFinite(it.lastMetricValue)) {
    return it.metricDirection === "higher-is-better" ? entry.metricValue > it.lastMetricValue : entry.metricValue < it.lastMetricValue;
  }
  if (entry.checkPassed === true) {
    if (it.attemptsUsed === 0 || it.lastFailureFingerprint) return true;
    const cmd = nonEmpty(entry.command) ? entry.command.trim() : null;
    if (cmd && !(it.passedCommands ?? []).includes(cmd)) return true;
    return false;
  }
  const seen = it.seenFailureFingerprints ?? [];
  if (nonEmpty(entry.failureFingerprint) && it.lastFailureFingerprint &&
      entry.failureFingerprint !== it.lastFailureFingerprint && !seen.includes(entry.failureFingerprint)) {
    return true;
  }
  return false;
}

function applyStopBoundary(it, goalMet) {
  if (goalMet === true) return 0;
  if (budgetExhausted(it)) {
    it.status = "stopped-budget";
    it.stopReason = `Исчерпан бюджет (попыток ${it.attemptsUsed}/${it.budget.maxAttempts}, команд ${it.commandRuns}/${it.budget.maxCommandRuns}, минут ${it.elapsedMinutes}/${it.budget.maxMinutes})`;
    it.nextSafeStep = "Сохранить состояние и взять независимую задачу из очереди";
    return 3;
  }
  if (it.consecutiveNoProgress >= it.budget.maxNoProgress) {
    it.status = "stopped-no-progress";
    it.stopReason = `Нет измеримого прогресса ${it.consecutiveNoProgress} попыток подряд (лимит ${it.budget.maxNoProgress})`;
    it.nextSafeStep = "Остановить текущую попытку, пересмотреть гипотезу или взять независимую задачу";
    return 3;
  }
  return 0;
}

export function recordAttempt(taskId, entry, { statePath = defaultStatePath(), now = new Date().toISOString() } = {}) {
  const inputErrors = validateAttemptInputs(entry);
  if (inputErrors.length) return { ok: false, exitCode: 2, errors: inputErrors };
  return withStateLock(statePath, () => {
    const gate = assertIterationRunnable(taskId, { statePath });
    if (!gate.ok) return { ok: false, exitCode: gate.exitCode, errors: [gate.reason], iteration: gate.iteration };

    const state = loadIterationState(statePath);
    const it = state.iterations[taskId];
    const attemptKey = nonEmpty(entry.attemptKey) ? entry.attemptKey.trim() : null;
    if (attemptKey && it.attemptKeys.includes(attemptKey)) return { ok: true, deduplicated: true, exitCode: 0, iteration: it, errors: [] };

    const rawTouched = Array.isArray(entry.touchedPaths) ? entry.touchedPaths.filter(nonEmpty) : [];
    const outOfScope = rawTouched.filter((file) => !pathWithinScope(file, it.scope));
    if (outOfScope.length || entry.outOfAuthority) {
      it.status = "stopped-authority";
      it.stopReason = outOfScope.length ? `Выход за согласованную область (scope): ${outOfScope.join(", ")}` : entry.authorityReason || "Выход за полномочия";
      it.nextSafeStep = "Откатить лишние правки или запросить согласование через NEED и взять независимую задачу";
      it.updatedAt = now;
      saveIterationState(state, statePath);
      return { ok: false, exitCode: 3, errors: [it.stopReason], iteration: it };
    }

    // Evaluate progress BEFORE mutating attemptsUsed, lastMetricValue, or seenFailureFingerprints.
    const improved = evaluateProgress(it, entry);
    if (attemptKey) it.attemptKeys.push(attemptKey);
    it.commandRuns += 1;
    if (entry.countsAsAttempt !== false) it.attemptsUsed += 1;
    const durationMinutes = entry.durationMinutes ?? 0;
    it.elapsedMinutes = Number((it.elapsedMinutes + durationMinutes).toFixed(3));
    it.consecutiveNoProgress = improved ? 0 : it.consecutiveNoProgress + 1;
    if (Number.isFinite(entry.metricValue)) it.lastMetricValue = entry.metricValue;

    it.seenFailureFingerprints = it.seenFailureFingerprints ?? [];
    it.passedCommands = it.passedCommands ?? [];
    if (entry.checkPassed === true) {
      it.lastFailureFingerprint = null;
      if (nonEmpty(entry.command) && !it.passedCommands.includes(entry.command.trim())) {
        it.passedCommands.push(entry.command.trim());
      }
    } else {
      const fp = nonEmpty(entry.failureFingerprint) ? entry.failureFingerprint.trim() : (it.lastFailureFingerprint || "check-failed");
      it.lastFailureFingerprint = fp;
      if (!it.seenFailureFingerprints.includes(fp)) it.seenFailureFingerprints.push(fp);
    }

    const normalizedTouched = rawTouched.map((p) => normalizeRelPath(p)).filter(Boolean);
    const verified = Boolean(entry.checkPassed && entry.countsAsVerification !== false);
    it.attempts.push({
      at: now, attemptKey, command: entry.command || null, checkPassed: Boolean(entry.checkPassed), verified,
      metricValue: Number.isFinite(entry.metricValue) ? entry.metricValue : null, durationMinutes, improved, touchedPaths: normalizedTouched, note: entry.note || null,
    });

    let exitCode = 0;
    if (entry.confirmedRootCause) {
      const rc = registerRootCause(state, {
        rootCause: entry.confirmedRootCause, taskId, author: entry.author || it.author,
        eventKey: entry.confirmedRootCause.eventKey || attemptKey || `${taskId}#${it.attemptsUsed}`, now,
      });
      it.rootCauseKey = rc.key;
      it.rootCauseKeys = allRootCauseKeys(it);
      if (rc.key && !it.rootCauseKeys.includes(rc.key)) it.rootCauseKeys.push(rc.key);
      it.policy = maxPolicy(it.policy, rc.policy);
      if (rc.escalated) {
        it.status = "escalated-review";
        it.stopReason = `3-й повтор первопричины «${rc.key}»: локальная заплатка запрещена до независимого пересмотра блока`;
        it.nextSafeStep = "Передать блок на независимый пересмотр (iteration review) и взять другую задачу";
        exitCode = 2;
      }
    }
    if (exitCode === 0) exitCode = applyStopBoundary(it, entry.goalMet);
    it.updatedAt = now;
    saveIterationState(state, statePath);
    return { ok: exitCode === 0, deduplicated: false, exitCode, iteration: it, errors: exitCode === 0 ? [] : [it.stopReason] };
  });
}

export function recordBlockReview(taskId, { reviewer, decision, statePath = defaultStatePath(), now = new Date().toISOString() } = {}) {
  if (!nonEmpty(reviewer) || !nonEmpty(decision)) return { ok: false, exitCode: 2, errors: ["Для пересмотра блока обязательны --reviewer и --decision"] };
  return withStateLock(statePath, () => {
    const state = loadIterationState(statePath);
    const it = state.iterations[taskId];
    const escalatedKey = it ? findEscalatedRootCause(state, it) ?? it.rootCauseKey : null;
    const rc = escalatedKey ? state.rootCauses[escalatedKey] : null;
    if (!rc) return { ok: false, exitCode: 2, errors: [`У итерации «${taskId}» нет эскалированной первопричины`] };
    const lastAuthor = rc.occurrences.at(-1)?.author || it.author;
    if (norm(reviewer) === norm(it.author) || norm(reviewer) === norm(lastAuthor)) {
      return { ok: false, exitCode: 2, errors: [`Независимый пересмотр не может утверждать сам автор (${reviewer})`] };
    }
    rc.escalated = false;
    rc.reviewDecision = { reviewer: reviewer.trim(), decision: decision.trim(), at: now, clearedUpToCount: rc.occurrences.length };
    const remainingEscalated = findEscalatedRootCause(state, it);
    if (remainingEscalated) {
      it.status = "escalated-review";
      it.stopReason = `Остаётся эскалированная первопричина «${remainingEscalated}»: требуется независимый пересмотр`;
      it.nextSafeStep = `Провести независимый пересмотр для «${remainingEscalated}»`;
    } else {
      it.status = "active";
      it.policy = "post-review-redesign";
      it.stopReason = null;
      it.nextSafeStep = `Выполнить переработку блока по решению ${reviewer.trim()}`;
    }
    it.updatedAt = now;
    saveIterationState(state, statePath);
    return { ok: !remainingEscalated, exitCode: remainingEscalated ? 2 : 0, iteration: it, rootCause: rc, errors: remainingEscalated ? [it.stopReason] : [] };
  });
}

function hasVerifiedPass(it) {
  return (it.attemptsUsed ?? 0) >= 1 && (it.attempts ?? []).some((a) => (a.verified !== undefined ? a.verified : a.checkPassed));
}

function validateFinishOutcome(opts, it) {
  const errors = [];
  if (opts.outcome === "no-changes-needed") {
    if (opts.openDefect === true) errors.push("Открытый подтверждённый дефект нельзя закрыть исходом no-changes-needed");
  } else if (opts.outcome === "delivered") {
    if (opts.checksPassed !== true) errors.push("Исход delivered требует реального прохождения проверок (checksPassed=true)");
    if (!hasVerifiedPass(it)) {
      errors.push("Исход delivered требует хотя бы одной зафиксированной успешной попытки проверки (recordAttempt с checkPassed=true)");
    }
    if (!nonEmpty(opts.beforeAfter)) errors.push("Исход delivered требует сравнения до/после (--before-after)");
    if (opts.controlsVerified !== true) errors.push("Исход delivered требует положительного и отрицательного контролей (controlsVerified=true)");
  } else if (opts.outcome === "deleted") {
    if (opts.checksPassed !== true) errors.push("Исход deleted требует подтверждённого сохранения гарантий проверками (checksPassed=true)");
    if (!hasVerifiedPass(it)) {
      errors.push("Исход deleted требует хотя бы одной зафиксированной успешной попытки проверки сохранения гарантий");
    }
    if (!Array.isArray(opts.removedItems) || !opts.removedItems.length) errors.push("Исход deleted требует списка удалённого (--removed)");
    if (opts.guaranteesPreserved !== true) errors.push("Исход deleted требует подтверждения сохранения гарантий (guaranteesPreserved=true)");
  }
  return errors;
}

function isStandardPath(pathLike) {
  const clean = normalizeRelPath(pathLike);
  return Boolean(clean && (clean === "standard" || clean.startsWith("standard/")));
}

function canFinishStatus(it) {
  if (it.status === "active") return true;
  // Allow finishing when budget hit on the final allowed attempt AND that final attempt passed verification.
  const last = (it.attempts ?? []).at(-1);
  return it.status === "stopped-budget" && Boolean(last && (last.verified !== undefined ? last.verified : last.checkPassed));
}

export function finishIteration(taskId, opts, { statePath = defaultStatePath(), now = new Date().toISOString() } = {}) {
  return withStateLock(statePath, () => {
    const state = loadIterationState(statePath);
    const it = state.iterations[taskId];
    if (!it) return { ok: false, exitCode: 2, errors: [`Итерация «${taskId}» не найдена`] };
    const errors = [];
    if (!canFinishStatus(it)) {
      errors.push(`Завершить можно только активную итерацию (или stopped-budget после успешной финальной проверки); текущий статус «${it.status}» (${it.stopReason || "требуется устранить причину остановки или открыть новую задачу"})`);
    }
    if (findEscalatedRootCause(state, it)) {
      errors.push("Нельзя завершить итерацию при эскалированной первопричине без независимого пересмотра блока");
    }
    if (!VALID_OUTCOMES.includes(opts.outcome)) errors.push(`Недопустимый исход «${opts.outcome}»; допустимы: ${VALID_OUTCOMES.join(", ")}`);
    if (opts.deliveryStage && opts.deliveryStage !== "ready-for-review") {
      errors.push(`Исполнитель не может ставить статус «${opts.deliveryStage}» (самоприёмка запрещена; допустимо только ready-for-review)`);
    }
    if (opts.weakenedChecks === true) errors.push("Ослабление порогов, подавление ошибок или фиктивная проверка запрещены");
    if (it.policy === "analyze-with-history" && !nonEmpty(opts.priorDecisionRef)) {
      errors.push("Повтор первопричины (2-й случай): обязательна ссылка на предыдущее решение (--prior-decision)");
    }
    if (!nonEmpty(opts.evidence)) errors.push("Обязательны доказательства проверки (--evidence)");
    errors.push(...validateFinishOutcome(opts, it));
    if (errors.length) return { ok: false, exitCode: 2, errors, iteration: it };

    const removedItems = (opts.removedItems || []).map((item) => normalizeRelPath(item) ?? String(item).trim()).filter(Boolean);
    const touchesStandard = it.scope.some(isStandardPath) ||
      it.attempts.some((a) => (a.touchedPaths || []).some(isStandardPath)) ||
      removedItems.some(isStandardPath);

    it.status = "finished";
    it.deliveryStage = "ready-for-review";
    it.outcome = opts.outcome;
    it.finishDetails = {
      evidence: opts.evidence.trim(), beforeAfter: opts.beforeAfter || null, priorDecisionRef: opts.priorDecisionRef || null,
      removedItems, controlsVerified: Boolean(opts.controlsVerified), guaranteesPreserved: Boolean(opts.guaranteesPreserved),
      checksPassed: Boolean(opts.checksPassed), requiresIndependentReview: Boolean(touchesStandard || opts.requiresIndependentReview),
      openDefect: Boolean(opts.openDefect), finishedAt: now,
    };
    it.stopReason = null;
    it.nextSafeStep = "Передать на независимую проверку (самоприёмка запрещена)";
    it.updatedAt = now;
    saveIterationState(state, statePath);
    return { ok: true, exitCode: 0, iteration: it, errors: [] };
  });
}

export function gateIteration(taskId, { statePath = defaultStatePath() } = {}) {
  const state = loadIterationState(statePath);
  const it = state.iterations[taskId];
  if (!it) return { ok: false, exitCode: 2, errors: [`Итерация «${taskId}» не найдена`] };
  const errors = [];
  if (it.status !== "finished") errors.push(`Статус итерации «${it.status}», ожидается finished`);
  if (it.deliveryStage !== "ready-for-review") errors.push(`Недопустимая стадия сдачи «${it.deliveryStage}» (ожидается ready-for-review)`);
  if (!VALID_OUTCOMES.includes(it.outcome)) errors.push(`Недопустимый исход: ${it.outcome}`);
  const escalatedKey = findEscalatedRootCause(state, it);
  if (escalatedKey) errors.push(`Первопричина «${escalatedKey}» остаётся на пересмотре`);
  if (!it.finishDetails || !nonEmpty(it.finishDetails.evidence)) errors.push("Отсутствуют доказательства завершения");
  if (it.policy === "analyze-with-history" && !nonEmpty(it.finishDetails?.priorDecisionRef)) {
    errors.push("Для 2-го повтора первопричины отсутствует ссылка на предыдущее решение (priorDecisionRef)");
  }
  if (it.finishDetails) {
    errors.push(...validateFinishOutcome({ ...it.finishDetails, outcome: it.outcome }, it));
  }
  return { ok: errors.length === 0, exitCode: errors.length === 0 ? 0 : 2, errors, iteration: it };
}

export function queueSummary({ statePath = defaultStatePath() } = {}) {
  const state = loadIterationState(statePath);
  const buckets = { active: [], readyForReview: [], stopped: [], escalated: [], needsOwner: [] };
  for (const item of Object.values(state.iterations)) {
    const escalatedRc = Boolean(findEscalatedRootCause(state, item));
    if (item.status === "escalated-review" || escalatedRc) buckets.escalated.push(item.taskId);
    else if (item.status === "needs-owner") buckets.needsOwner.push(item.taskId);
    else if (item.status.startsWith("stopped-")) buckets.stopped.push(item.taskId);
    else if (item.status === "finished") buckets.readyForReview.push(item.taskId);
    else buckets.active.push(item.taskId);
  }
  return { ...buckets, nextUnblocked: buckets.active[0] ?? null };
}

export function computeAttemptKey({ taskId, command, treeFingerprint }) {
  if (!nonEmpty(treeFingerprint)) return null;
  return createHash("sha256").update(`${taskId}\n${command}\n${treeFingerprint}`).digest("hex").slice(0, 16);
}

/** Collects content-hashed git tree fingerprint and UTF-8 touched paths (including rename sources and branch diff vs base). */
export function collectGitTreeSnapshot({ root = ".", base = null } = {}) {
  const absRoot = resolve(root);
  const runGit = (args) => execFileSync("git", args, { cwd: absRoot, encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "ignore"] });
  try {
    const head = runGit(["rev-parse", "HEAD"]).trim();
    const porcelainZ = runGit(["status", "--porcelain=v1", "-z", "-uall"]);
    const tokens = porcelainZ.split("\0");
    const touched = new Set();
    const untracked = [];
    for (let i = 0; i < tokens.length; i++) {
      const entry = tokens[i];
      if (!entry || entry.length < 4) continue;
      const xy = entry.slice(0, 2);
      const fileA = entry.slice(3);
      if (fileA) touched.add(fileA);
      if (xy.includes("R") || xy.includes("C")) {
        const orig = tokens[++i];
        if (orig) touched.add(orig);
      }
      if (xy === "??" && fileA) untracked.push(fileA);
    }
    if (nonEmpty(base)) {
      try {
        const branchDiffZ = runGit(["diff", "--name-only", "-z", `${base}...HEAD`]);
        for (const p of branchDiffZ.split("\0")) if (p) touched.add(p);
      } catch { /* base may be a synthetic label outside git */ }
    }
    const hash = createHash("sha256");
    hash.update(head).update("\0").update(porcelainZ).update("\0");
    hash.update(runGit(["diff", "--binary", "HEAD"])).update("\0");
    for (const rel of untracked.sort()) {
      const full = join(absRoot, rel);
      hash.update(rel).update("\0");
      try {
        const st = lstatSync(full);
        if (st.isFile()) hash.update(readFileSync(full));
        else hash.update(st.isSymbolicLink() ? "symlink" : "other");
      } catch { hash.update("missing"); }
      hash.update("\0");
    }
    return { ok: true, treeFingerprint: hash.digest("hex"), touchedPaths: [...touched].sort() };
  } catch {
    return { ok: false, treeFingerprint: null, touchedPaths: [] };
  }
}

function parseFlags(args) {
  const flags = {};
  const positional = [];
  for (let i = 0; i < args.length; i++) {
    if (args[i].startsWith("--")) {
      const key = args[i].slice(2);
      const next = args[i + 1];
      if (!next || next.startsWith("--")) flags[key] = true;
      else { flags[key] = next; i++; }
    } else positional.push(args[i]);
  }
  return { flags, positional };
}

const CLI_HANDLERS = {
  start(flags, _pos, { root, statePath }) {
    if (!flags.spec) return { ok: false, exitCode: 1, errors: ["Укажите --spec <файл|->"] };
    const raw = readFileSync(flags.spec === "-" ? 0 : resolve(root, flags.spec), "utf8");
    const r = startIteration(JSON.parse(raw), { statePath });
    return { ...r, message: `Итерация ${r.iteration?.taskId}: ${r.iteration?.status} (${r.iteration?.policy})` };
  },
  record(flags, pos, { statePath }) {
    if (!pos[0]) return { ok: false, exitCode: 1, errors: ["Укажите <taskId>"] };
    const r = recordAttempt(pos[0], {
      attemptKey: flags["attempt-key"], command: flags.command, checkPassed: isTrue(flags.passed), goalMet: isTrue(flags["goal-met"]),
      progressImproved: isTrue(flags.improved), metricValue: flags.metric !== undefined ? Number(flags.metric) : undefined,
      durationMinutes: flags.minutes !== undefined ? Number(flags.minutes) : 0, failureFingerprint: flags.fingerprint,
      touchedPaths: flags.touched ? String(flags.touched).split(",").filter(Boolean) : [], note: flags.note,
    }, { statePath });
    return { ...r, message: `Попытка ${pos[0]}: ${r.deduplicated ? "дубль пропущен" : r.iteration?.status}` };
  },
  finish(flags, pos, { statePath }) {
    if (!pos[0]) return { ok: false, exitCode: 1, errors: ["Укажите <taskId>"] };
    const r = finishIteration(pos[0], {
      outcome: flags.outcome, evidence: flags.evidence, beforeAfter: flags["before-after"], priorDecisionRef: flags["prior-decision"],
      deliveryStage: flags.stage, openDefect: isTrue(flags["open-defect"]), weakenedChecks: isTrue(flags.weakened),
      checksPassed: isTrue(flags["checks-passed"]), controlsVerified: isTrue(flags["controls-verified"]),
      guaranteesPreserved: isTrue(flags["guarantees-preserved"]),
      removedItems: flags.removed ? String(flags.removed).split(",").filter(Boolean) : [],
    }, { statePath });
    return { ...r, message: `Итерация ${pos[0]} завершена: ${r.iteration?.outcome} (${r.iteration?.deliveryStage})` };
  },
  review(flags, pos, { statePath }) {
    if (!pos[0]) return { ok: false, exitCode: 1, errors: ["Укажите <taskId>"] };
    const r = recordBlockReview(pos[0], { reviewer: flags.reviewer, decision: flags.decision, statePath });
    return { ...r, message: `Независимый пересмотр ${pos[0]} принят (${flags.reviewer})` };
  },
  gate(_flags, pos, { statePath }) {
    if (!pos[0]) return { ok: false, exitCode: 1, errors: ["Укажите <taskId>"] };
    const r = gateIteration(pos[0], { statePath });
    return { ...r, message: `Шлюз сдачи ${pos[0]}: OK (${r.iteration?.outcome}, ${r.iteration?.deliveryStage})` };
  },
  status(_flags, pos, { statePath }) {
    if (pos[0]) {
      const it = loadIterationState(statePath).iterations[pos[0]];
      if (!it) return { ok: false, exitCode: 2, errors: [`Итерация «${pos[0]}» не найдена`] };
      return { ok: true, exitCode: 0, iteration: it, message: `${it.taskId}: ${it.status} · ${it.deliveryStage} · попыток ${it.attemptsUsed}/${it.budget.maxAttempts}` };
    }
    const s = queueSummary({ statePath });
    return { ok: true, exitCode: 0, ...s, message: `Активных: ${s.active.length} · готово: ${s.readyForReview.length} · остановлено: ${s.stopped.length} · на пересмотре: ${s.escalated.length} · следующая: ${s.nextUnblocked ?? "нет"}` };
  },
  queue(_flags, _pos, { statePath }) {
    const s = queueSummary({ statePath });
    return { ok: true, exitCode: 0, ...s, message: `Следующая независимая задача: ${s.nextUnblocked ?? "нет"} (активных: ${s.active.join(", ") || "нет"})` };
  },
};

export function runIterationCli(args, { root = "." } = {}) {
  const [command, ...rest] = args;
  const { flags, positional } = parseFlags(rest);
  const statePath = flags.state ? resolve(root, flags.state) : defaultStatePath(root);
  const handler = CLI_HANDLERS[command];
  const result = handler
    ? handler(flags, positional, { root, statePath })
    : { ok: false, exitCode: 1, errors: ["Использование: npm run check -- iteration start|record|finish|review|gate|status|queue ..."] };
  if (flags.json) console.log(JSON.stringify(result, null, 2));
  else if (result.ok) console.log(result.message || `iteration ${command}: OK`);
  else console.error((result.errors || [result.reason || "Ошибка"]).join("\n"));
  return result.exitCode ?? (result.ok ? 0 : 1);
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  process.exitCode = runIterationCli(process.argv.slice(2));
}
