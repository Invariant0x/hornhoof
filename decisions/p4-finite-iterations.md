# P4 · Contract of "Finite iterations and continuous improvement"

**Status:** candidate for Lisa's check and the system owner's approval (the owner approved the process rule on 18 December 2026).

**Scope:** existing and new projects created by the canon.

**Boundary:** the contract fixes the state format, invariants, commands and hook points **before the code** in `standard/iterations.mjs`, `standard/check.mjs`, `standard/cycle.mjs` and `standard/feature.mjs`. It does not change the M03 canon and release check files (`standard/canon/*`, `standard/canon-check.mjs`, `standard/release.mjs`).

---

## 1. Data model and storage

Iteration state lives outside tracked sources: `.history/iterations.json` by default (`.history` is ignored by git and by the canon check `tree.mjs` for all project kinds), or `--state <path>` / `HORNHOOF_ITERATION_STATE`.

Writes are atomic (temporary file + `renameSync`), so a restart, a change of performer or a broken command loses no history.

```json
{
  "version": 1,
  "iterations": {
    "<taskId>": {
      "taskId": "p4-cost-audit",
      "title": "Remove a duplicate check without losing coverage",
      "author": "neon-stream-2",
      "goal": "Cut the cost of the short control loop without losing rules",
      "base": "6894ec98ba35404aa7e3838fdba3e513df49e8ac",
      "baseline": { "metric": "short_check_ms", "value": 4200, "repro": "..." },
      "expectedOutcome": "The repeated boundary run is gone, all rules green",
      "allowedRisk": "Changes in standard/ only, public contracts unchanged",
      "scope": ["standard/"],
      "budget": { "maxAttempts": 4, "maxMinutes": 45, "maxCommandRuns": 20, "maxNoProgress": 2 },
      "stopCondition": "Goal reached, or budget spent / no progress",
      "rootCause": { "cause": "duplicate-boundary-pass", "context": "standard/check" },
      "status": "active",
      "deliveryStage": "in-progress",
      "policy": "repro-and-verify",
      "attemptsUsed": 0,
      "commandRuns": 0,
      "elapsedMinutes": 0,
      "consecutiveNoProgress": 0,
      "lastMetricValue": 4200,
      "lastFailureFingerprint": null,
      "attemptKeys": [],
      "attempts": [],
      "outcome": null,
      "stopReason": null,
      "nextSafeStep": null,
      "createdAt": "2026-12-18T10:05:00.000Z",
      "updatedAt": "2026-12-18T10:05:00.000Z"
    }
  },
  "rootCauses": {
    "<cause>::<context>": {
      "cause": "duplicate-boundary-pass",
      "context": "standard/check",
      "occurrences": [
        {
          "eventKey": "<taskId>@<base>",
          "taskId": "p4-cost-audit",
          "author": "neon-stream-2",
          "at": "2026-12-18T10:05:00.000Z",
          "decisionRef": null
        }
      ],
      "escalated": false,
      "reviewDecision": null
    }
  }
}
```

---

## 2. Invariants (mandatory automatic checks)

1. **One iteration, one confirmed problem (before it starts):**
   - `start` refuses (`exit 2`) without `taskId`, `goal`, `base`, `baseline` (measurement or reproducible defect), `expectedOutcome`, `allowedRisk`, `scope`, `budget` (`maxAttempts >= 1`, `maxMinutes > 0`, `maxCommandRuns >= 1`) and `stopCondition`.
   - A task touching unsettled rights, data or behaviour (`requiresOwnerDecision: true`) goes to `needs-owner` (`exit 3`) before any code edit.
2. **1st / 2nd / 3rd repeat of one root cause:**
   - The key is the normalised pair `(cause, context)`, **never a file name alone**: different causes in one file have different keys.
   - Repeating a command/event (`eventKey` / `attemptKey`), changing `author`, renaming `title` or restarting **neither resets** history **nor duplicates** a counted event.
   - **1st case (`count = 1`):** `policy = "repro-and-verify"` (reproduce the defect, verify the result).
   - **2nd (`count = 2`):** `policy = "analyze-with-history"` (a link to the previous decision `priorDecisionRef` is required before finishing).
   - **3rd and later (`count >= 3`):** **hard escalation `status = "escalated-review"` (`exit 2`)**: no local patch until the whole block is independently reviewed. Only a separate `review` record by a performer other than the author of the last attempt (`reviewer !== author`), with the decision on the block, lifts it.
3. **Finite budget, no progress, limits of authority:**
   - At `attemptsUsed >= budget.maxAttempts`, `elapsedMinutes >= budget.maxMinutes` or `commandRuns >= budget.maxCommandRuns` without the goal: `status = "stopped-budget"` (`exit 3`), with `stopReason` and `nextSafeStep`.
   - After `maxNoProgress` (default `2`) attempts in a row without measurable progress (metric not better, failure/result fingerprint unchanged): `status = "stopped-no-progress"` (`exit 3`).
   - Changed files outside `scope` (or going beyond authority unagreed): `status = "stopped-authority"` (`exit 3`).
   - A stopped or escalated iteration **never blocks** other independent tasks (`queue` shows the next unblocked one).
4. **Right to delete and to finish without code:**
   - `finish` accepts three outcomes:
     - `delivered`: goal reached, with `before`/`after`, positive and negative controls, real checks passed (`checksPassed === true`).
     - `deleted`: code, dependency, dead path or redundant test removed with proof that guarantees hold (a negative diff is allowed and encouraged).
     - `no-changes-needed`: an audit showed no argued benefit from code edits; **forbidden (`exit 2`)** while a confirmed defect stays open (`openDefect === true`).
5. **No self-acceptance, no weakened checks:**
   - The author may only set `deliveryStage = "ready-for-review"`; `"accepted"` and `"installed"` are forbidden to the author (`exit 2`), especially for edits in `standard/`.
   - Any flag weakening thresholds, suppressing errors or faking a check (`weakenedChecks: true`, or `checksPassed !== true` for `delivered`/`deleted`) is refused (`exit 2`).

---

## 3. Hooks in the real run path

1. **`npm run check -- iteration <cmd> ...`** (via `standard/cycle.mjs` and `standard/check.mjs`):
   - `start --spec <file|->`: registers, checks the passport and the repeat rule.
   - `record <taskId> ...`: an attempt, measurement, touched paths, check status; deduplicated by `attemptKey`.
   - `finish <taskId> --outcome delivered|deleted|no-changes-needed ...`: closes into `ready-for-review` after all invariants.
   - `review <taskId> --reviewer <id> --decision <text>`: independent review (not the author) that lifts the 3rd-repeat escalation.
   - `gate <taskId>`: before hand-in (`0` only for a validly finished `ready-for-review` iteration with evidence).
   - `status [taskId]` / `queue`: the task or the whole queue with the next independent task.
2. **Interception in `npm run check -- <target>`:** with `--iteration <taskId>` or `HORNHOOF_ITERATION=<taskId>`, `standard/check.mjs`
   - **before** the run refuses (`exit 2/3`) a task in `escalated-review`, `stopped-*` or `needs-owner`;
   - **during** measures the time;
   - **after** records the result in `.history/iterations.json` (same command on the same tree state counted once; budget and no-progress counter updated).
3. **Interception in `npm run feature -- add|apply ...`:** with `HORNHOOF_ITERATION=<taskId>` the generator refuses new slices while the iteration is stopped or escalated.

---

## 4. Exit codes

| Code | Meaning |
|---|---|
| `0` | Passed; iteration active or validly finished (`ready-for-review`). |
| `1` | The command or check tool failed, or bad call syntax. |
| `2` | Refused by a rule: incomplete passport, 3rd repeat (`escalated-review`), self-acceptance, weakened checks, closing an open defect as `no-changes-needed`. |
| `3` | Stopped at a limit: budget (`stopped-budget`), no progress (`stopped-no-progress`), outside authority/scope (`stopped-authority`) or owner decision needed (`needs-owner`). |

---

## 5. Examples

```bash
# 1. Start (survives a restart in .history/iterations.json)
npm run check -- iteration start --spec path/to/spec.json

# 2. A working check that counts attempt, budget and progress
HORNHOOF_ITERATION=my-task npm run check -- canon

# 3. Hand-in gate (delivered, deleted, or no-changes-needed without an open defect)
npm run check -- iteration finish my-task --outcome no-changes-needed --evidence "Audit: no duplicates or defects found"
npm run check -- iteration gate my-task

# 4. Next independent task when the current one is stopped
npm run check -- iteration queue
```
