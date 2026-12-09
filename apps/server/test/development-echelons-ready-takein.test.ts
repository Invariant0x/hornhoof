import { and, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, approvalPolicies, departments, tasks, turnReleases, turns } from '../src/db/schema.js';
import { answer, ask, createTask, loadTask, report, submit, verdict } from '../src/modules/tasks/engine.js';
import { recordRelease } from '../src/modules/tasks/releases.js';
import type { CompareResult, TreeReader } from '../src/modules/testruns/compare.js';
import { BASE, HEAD } from './development-echelons-fixture.js';
import { testsFixture, verified } from './development-echelons-verification.js';

const TURN_OLD = '6'.repeat(40);
const TURN_HEAD = '7'.repeat(40);
const TURN_LATER = '8'.repeat(40);
const MERGED = 'e'.repeat(40);
const MERGED_2 = 'f'.repeat(40);
const EXTRA = '9'.repeat(40);
const STRAY = '5'.repeat(40);
const OWN = ['logic/totals.ts'];
const FROM_TURN = ['logic/rates.ts'];
const CAPPED = 'capped';

type Edge = { paths: string[] | typeof CAPPED; commits?: { sha: string; parents: string[] }[] };

async function readyTakeInFixture(options: {
  inTurn?: boolean;
  riskClass?: 'none' | 'security';
  scope?: string[];
  edges?: Record<string, Edge>;
  heads?: Record<string, string>;
} = {}) {
  const f = await testsFixture();
  if (options.riskClass === 'security' || options.scope) {
    const created = await f.create({
      riskClass: options.riskClass ?? 'none',
      paths: options.scope ?? OWN,
    });
    f.task = created.task;
    const initialBranch = `task-${f.task.number}`;
    f.ctx.readCommit = async (_repo, want) => ({
      branch: 'branch' in want ? want.branch : initialBranch,
      commitSha: 'branch' in want && want.branch === 'main' ? BASE : HEAD,
    });
    await submit(f.ctx, f.author.id, f.task.id, { summary: 'Keep totals.', evidence: 'Focused checks.', review: { baseCommit: BASE } });
    await verdict(f.ctx, f.reviewer.id, f.task.id, { pass: true, comment: 'Reviewed.', reviewedCommit: HEAD });
    if (options.riskClass === 'security') {
      await verdict(f.ctx, f.security.id, f.task.id, { pass: true, comment: 'Security checked.', reviewedCommit: HEAD });
    }
    const snap = (await f.detail(f.task.id)).echelons;
    await report(f.ctx, f.tester.id, f.task.id, verified(snap));
  } else {
    await report(f.ctx, f.tester.id, f.task.id, f.verified());
  }

  const branchName = `task-${f.task.number}`;
  let lineBranch = 'main';
  let turnId: string | null = null;
  if (options.inTurn !== false) {
    const [turn] = await f.db.select().from(turns).where(and(eq(turns.companyId, f.task.companyId), eq(turns.departmentId, f.task.departmentId!), eq(turns.status, 'open')));
    lineBranch = `turn-${turn!.number}`;
    turnId = turn!.id;
  } else {
    const [product] = await f.db.insert(departments).values({
      companyId: f.task.companyId,
      parentId: f.task.departmentId!,
      roleCode: 'DEV',
      repoUrl: 'https://github.com/acme/app.git',
    }).returning();
    await f.db.update(tasks).set({ productId: product!.id, turnId: null }).where(eq(tasks.id, f.task.id));
  }

  const heads: Record<string, string> = {
    main: options.inTurn === false ? TURN_HEAD : BASE,
    ...(options.inTurn !== false ? { [lineBranch]: TURN_HEAD } : {}),
    [branchName]: MERGED,
    ...options.heads,
  };

  const turnCommits = [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }];
  const ownCommits = [{ sha: HEAD, parents: [BASE] }];
  const mergeCommit = { sha: MERGED, parents: [HEAD, TURN_HEAD] };

  const edges: Record<string, Edge> = {
    [`${BASE}..${HEAD}`]: { paths: OWN, commits: ownCommits },
    [`${BASE}..${TURN_OLD}`]: { paths: FROM_TURN, commits: [{ sha: TURN_OLD, parents: [BASE] }] },
    [`${TURN_OLD}..${TURN_HEAD}`]: { paths: FROM_TURN, commits: [{ sha: TURN_HEAD, parents: [TURN_OLD] }] },
    [`${BASE}..${TURN_HEAD}`]: { paths: FROM_TURN, commits: turnCommits },
    [`${TURN_HEAD}..${TURN_HEAD}`]: { paths: [], commits: [] },
    [`${BASE}..${BASE}`]: { paths: [], commits: [] },
    [`${MERGED}..${MERGED}`]: { paths: [], commits: [] },
    [`${TURN_HEAD}..${MERGED}`]: { paths: OWN, commits: [...ownCommits, mergeCommit] },
    [`${HEAD}..${MERGED}`]: { paths: FROM_TURN, commits: [...turnCommits, mergeCommit] },
    [`${BASE}..${MERGED}`]: { paths: [...OWN, ...FROM_TURN], commits: [...ownCommits, ...turnCommits, mergeCommit] },
    ...options.edges,
  };

  f.ctx.readCommit = async (_repo, want) => {
    const branch = 'branch' in want ? want.branch : `task-${want.task}`;
    const sha = heads[branch];
    return sha ? { branch, commitSha: sha } : { problem: `The repository has no branch ${branch}.`, missing: true };
  };
  f.ctx.readCompare = async (_repo, refs): Promise<CompareResult> => {
    const edge = edges[`${refs.base}..${refs.head}`];
    if (!edge) return { complete: false, reason: 'not-an-ancestor' };
    if (edge.paths === CAPPED) {
      return { complete: false, reason: 'too-many-files', lineage: { baseSha: refs.base, headSha: refs.head, commits: edge.commits ?? [] } };
    }
    return { complete: true, baseSha: refs.base, headSha: refs.head, paths: edge.paths, diff: '@@ -1 +1 @@\n-old\n+new', commits: edge.commits ?? [] };
  };

  const initialReady = (await f.detail(f.task.id)).echelons;
  return { ...f, branchName, lineBranch, turnId, heads, edges, initialReady };
}

describe('submitting and accepting a take-in merge in phase ready (#2308)', () => {
  it('lets the executor submit a clean take-in in ready without rerunning Tests, wakes the head, and accepts the merge', async () => {
    const f = await readyTakeInFixture();
    const moved = await submit(f.ctx, f.author.id, f.task.id, {
      summary: `Merged ${f.lineBranch} into ${f.branchName}.`,
      evidence: 'tsc --noEmit && eslint logic/totals.ts: exit 0',
      review: { baseCommit: TURN_HEAD },
    });
    expect(moved.task).toMatchObject({ status: 'open', assigneeAgentId: f.head.id });
    expect(moved.wakes).toMatchObject([{ agentId: f.head.id, taskId: f.task.id, why: 'reviewed' }]);

    const ready = (await f.detail(f.task.id)).echelons;
    expect(ready).toMatchObject({ phase: 'ready', stage: 'tests', candidateId: f.initialReady.candidateId, revision: f.initialReady.revision + 1 });

    f.heads[f.lineBranch] = MERGED;
    const accepted = await report(f.ctx, f.head.id, f.task.id, {
      done: true,
      summary: `Fast-forwarded ${f.lineBranch} to ${MERGED}.`,
      acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED },
    });
    expect(accepted.task).toMatchObject({ status: 'done', assigneeAgentId: null, turnId: f.turnId });
    expect((await f.detail(f.task.id)).log.findLast(e => e.kind === 'report')?.data).toMatchObject({
      acceptedCandidate: {
        candidateId: f.initialReady.candidateId,
        commit: HEAD,
        integration: { branch: f.lineBranch, commit: MERGED, takeIn: { commit: MERGED, baseCommit: TURN_HEAD, line: f.lineBranch } },
      },
    });
  });

  it('lets the head submit a clean take-in in ready (#2145 shape) and covers the take-in merge at release_turn without hiding stray commits', async () => {
    const f = await readyTakeInFixture({ riskClass: 'security' });
    /* Another checked task (#2381) brought TURN_OLD..TURN_HEAD into the turn before #2145 merged the turn in. */
    const other = (await f.create({ paths: FROM_TURN })).task;
    f.heads[`task-${other.number}`] = TURN_HEAD;
    f.edges[`${BASE}..${TURN_HEAD}`] = { paths: FROM_TURN, commits: [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }] };
    await submit(f.ctx, f.author.id, other.id, { summary: 'Rates.', evidence: 'Checks pass.', review: { baseCommit: BASE } });
    await verdict(f.ctx, f.reviewer.id, other.id, { pass: true, comment: 'OK.', reviewedCommit: TURN_HEAD });
    const otherAtTests = (await f.detail(other.id)).echelons;
    await report(f.ctx, f.tester.id, other.id, verified(otherAtTests));
    const otherReady = (await f.detail(other.id)).echelons;
    await report(f.ctx, f.head.id, other.id, {
      done: true,
      summary: 'Accepted into turn.',
      acceptance: { candidateId: otherReady.candidateId!, revision: otherReady.revision, integrationCommit: TURN_HEAD },
    });

    const moved = await submit(f.ctx, f.head.id, f.task.id, {
      summary: `Took ${f.lineBranch} (${TURN_HEAD}) into ${f.branchName}.`,
      evidence: 'tsc --noEmit && eslint: exit 0',
      review: { baseCommit: TURN_HEAD },
    });
    expect(moved.wakes).toEqual([]);
    const ready = (await f.detail(f.task.id)).echelons;
    expect(ready).toMatchObject({ phase: 'ready', candidateId: f.initialReady.candidateId });

    f.heads[f.lineBranch] = MERGED;
    await report(f.ctx, f.head.id, f.task.id, {
      done: true,
      summary: `Fast-forwarded ${f.lineBranch} to ${MERGED}.`,
      acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED },
    });

    await f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
    await f.db.update(departments).set({ autonomousRelease: true }).where(eq(departments.id, f.task.departmentId!));
    f.ctx.readCi = async () => ({ state: 'green', checks: 4 });
    const releaseTask = (await createTask(f.ctx, { agentId: f.head.id }, {
      title: 'Release turn', brief: 'Release.', body: 'Release.',
      departmentId: f.task.departmentId!, assigneeAgentId: f.head.id, executor: false, resultKind: 'coordination', small: true, riskClass: 'none',
    })).task;

    const released = await recordRelease(f.ctx, f.head.id, f.task.companyId, { task: releaseTask.number, commit: MERGED });
    expect(released).toMatchObject({ commit: MERGED, covered: true, uncovered: [], autonomousReleaseId: expect.any(String) });

    /* If an unchecked commit was on the turn side of the merge, the ready take-in never covers it. */
    f.edges[`${BASE}..${MERGED}`] = {
      paths: [...OWN, ...FROM_TURN],
      commits: [{ sha: STRAY, parents: [BASE] }, { sha: TURN_OLD, parents: [STRAY] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, { sha: HEAD, parents: [BASE] }, { sha: MERGED, parents: [HEAD, TURN_HEAD] }],
    };
    const nextCommit = '4'.repeat(40);
    f.heads[f.lineBranch] = nextCommit;
    f.edges[`${BASE}..${nextCommit}`] = {
      paths: [...OWN, ...FROM_TURN],
      commits: [...f.edges[`${BASE}..${MERGED}`]!.commits!, { sha: nextCommit, parents: [MERGED] }],
    };
    await expect(recordRelease(f.ctx, f.head.id, f.task.companyId, { task: releaseTask.number, commit: nextCommit }))
      .rejects.toMatchObject({ status: 403, message: expect.stringContaining(STRAY) as unknown });
  });

  it('supports a clean main-line take-in for a product repository and chained take-ins when the turn advances again', async () => {
    const product = await readyTakeInFixture({ inTurn: false });
    await fProductTakeIn(product);

    const chained = await readyTakeInFixture();
    await submit(chained.ctx, chained.author.id, chained.task.id, {
      summary: 'First take-in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    chained.heads[chained.lineBranch] = TURN_LATER;
    chained.heads[chained.branchName] = MERGED_2;
    const laterTurnCommits = [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, { sha: TURN_LATER, parents: [TURN_HEAD] }];
    const firstMerge = { sha: MERGED, parents: [HEAD, TURN_HEAD] };
    const secondMerge = { sha: MERGED_2, parents: [MERGED, TURN_LATER] };
    chained.edges[`${BASE}..${TURN_LATER}`] = { paths: FROM_TURN, commits: laterTurnCommits };
    chained.edges[`${TURN_HEAD}..${TURN_LATER}`] = { paths: FROM_TURN, commits: [{ sha: TURN_LATER, parents: [TURN_HEAD] }] };
    chained.edges[`${TURN_LATER}..${TURN_LATER}`] = { paths: [], commits: [] };
    chained.edges[`${TURN_LATER}..${MERGED_2}`] = { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }, firstMerge, secondMerge] };
    chained.edges[`${MERGED}..${MERGED_2}`] = { paths: FROM_TURN, commits: [{ sha: TURN_LATER, parents: [TURN_HEAD] }, secondMerge] };
    chained.edges[`${HEAD}..${MERGED_2}`] = { paths: FROM_TURN, commits: [...laterTurnCommits, firstMerge, secondMerge] };

    await submit(chained.ctx, chained.author.id, chained.task.id, {
      summary: 'Second take-in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_LATER },
    });
    const ready = (await chained.detail(chained.task.id)).echelons;
    chained.heads[chained.lineBranch] = MERGED_2;
    /* Accepting the superseded first merge is refused; accepting the latest merge succeeds. */
    await expect(report(chained.ctx, chained.head.id, chained.task.id, {
      done: true, summary: 'Stale merge.', acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(MERGED_2) as unknown });
    const done = await report(chained.ctx, chained.head.id, chained.task.id, {
      done: true, summary: 'Latest merge.', acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED_2 },
    });
    expect(done.task.status).toBe('done');
  });

  it('refuses ready submissions from anyone other than an available executor or head', async () => {
    const f = await readyTakeInFixture();
    for (const caller of [f.reviewer.id, f.tester.id, f.security.id]) {
      await expect(submit(f.ctx, caller, f.task.id, {
        summary: 'Not mine.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD },
      })).rejects.toMatchObject({ status: 403, message: expect.stringContaining('is not waiting for your work') as unknown });
    }
    await f.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, f.author.id));
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Switched off executor.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD },
    })).rejects.toMatchObject({ status: 403, message: expect.stringContaining('is not waiting for your work') as unknown });
    expect((await f.detail(f.task.id)).echelons).toEqual(f.initialReady);
  });

  it('refuses a take-in against a non-current line commit or stale main when the turn moved ahead', async () => {
    const f = await readyTakeInFixture();
    f.edges[`${TURN_OLD}..${MERGED}`] = { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }, { sha: MERGED, parents: [HEAD, TURN_OLD] }] };
    f.edges[`${HEAD}..${MERGED}`] = { paths: FROM_TURN, commits: [{ sha: TURN_OLD, parents: [BASE] }, { sha: MERGED, parents: [HEAD, TURN_OLD] }] };
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Old turn commit.', evidence: 'Checks.', review: { baseCommit: TURN_OLD },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`merges the current head of ${f.lineBranch}`) as unknown });

    /* Main moved to EXTRA (hotfix), while turn-N is at TURN_HEAD which MERGED does not hold. */
    f.heads.main = EXTRA;
    delete f.edges[`${TURN_HEAD}..${MERGED}`];
    f.edges[`${BASE}..${EXTRA}`] = { paths: FROM_TURN, commits: [{ sha: EXTRA, parents: [BASE] }] };
    f.edges[`${EXTRA}..${MERGED}`] = { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }, { sha: MERGED, parents: [HEAD, EXTRA] }] };
    f.edges[`${HEAD}..${MERGED}`] = { paths: FROM_TURN, commits: [{ sha: EXTRA, parents: [BASE] }, { sha: MERGED, parents: [HEAD, EXTRA] }] };
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Main without turn.', evidence: 'Checks.', review: { baseCommit: EXTRA },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(TURN_HEAD) as unknown });
    expect((await f.detail(f.task.id)).echelons).toEqual(f.initialReady);

    /* When the open turn branch is unreadable (not missing), taking main in fails closed; when missing, main is allowed. */
    const baseReadCommit = f.ctx.readCommit!;
    f.ctx.readCommit = async (repo, want, timeout) =>
      'branch' in want && want.branch === f.lineBranch ? { problem: 'GitHub timeout.' } : baseReadCommit(repo, want, timeout);
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Main with unreadable turn.', evidence: 'Checks.', review: { baseCommit: EXTRA },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(f.lineBranch) as unknown });

    delete f.heads[f.lineBranch];
    f.ctx.readCommit = baseReadCommit;
    await submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Main before turn branch exists.', evidence: 'tsc && eslint exit 0', review: { baseCommit: EXTRA },
    });
    const readyOnMain = (await f.detail(f.task.id)).echelons;
    expect(readyOnMain).toMatchObject({ phase: 'ready', candidateId: f.initialReady.candidateId });

    f.heads[f.lineBranch] = MERGED;
    const acceptedMainTakeIn = await report(f.ctx, f.head.id, f.task.id, {
      done: true, summary: 'Created turn branch at main take-in.',
      acceptance: { candidateId: readyOnMain.candidateId!, revision: readyOnMain.revision, integrationCommit: MERGED },
    });
    expect(acceptedMainTakeIn.task).toMatchObject({ status: 'done', turnId: f.turnId });
  });

  it.each([
    ['an extra commit before the merge on the candidate side', [{ sha: EXTRA, parents: [HEAD] }, { sha: MERGED, parents: [EXTRA, TURN_HEAD] }]],
    ['an extra commit on top of the merge', [{ sha: EXTRA, parents: [HEAD, TURN_HEAD] }, { sha: MERGED, parents: [EXTRA] }]],
    ['an extra commit on the second parent side', [{ sha: EXTRA, parents: [TURN_HEAD] }, { sha: MERGED, parents: [HEAD, EXTRA] }]],
    ['reversed merge parents', [{ sha: MERGED, parents: [TURN_HEAD, HEAD] }]],
    ['an octopus merge with a third parent', [{ sha: MERGED, parents: [HEAD, TURN_HEAD, EXTRA] }]],
  ])('refuses a ready take-in with %s', async (_case, tailCommits) => {
    const f = await readyTakeInFixture();
    f.edges[`${HEAD}..${MERGED}`] = { paths: FROM_TURN, commits: [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, ...tailCommits] };
    f.edges[`${TURN_HEAD}..${MERGED}`] = { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }, ...tailCommits] };
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Smuggled commit.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining('single two-parent merge') as unknown });
    expect((await f.detail(f.task.id)).echelons).toEqual(f.initialReady);
  });

  it('refuses a merge that alters files the line did not bring or non-task files inside a broad scope', async () => {
    const unbrought = await readyTakeInFixture();
    unbrought.edges[`${HEAD}..${MERGED}`] = { ...unbrought.edges[`${HEAD}..${MERGED}`]!, paths: [...FROM_TURN, ...OWN] };
    await expect(submit(unbrought.ctx, unbrought.author.id, unbrought.task.id, {
      summary: 'Edited own file unbrought.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining('logic/totals.ts') as unknown });

    const broad = await readyTakeInFixture({ scope: ['logic/**'] });
    broad.edges[`${TURN_HEAD}..${MERGED}`] = { ...broad.edges[`${TURN_HEAD}..${MERGED}`]!, paths: [...OWN, 'logic/rates.ts'] };
    await expect(submit(broad.ctx, broad.author.id, broad.task.id, {
      summary: 'Altered rates.ts.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining('logic/rates.ts') as unknown });
  });

  it('sends a take-in merge that changes the task files back to Tests, then accepts it once Tests passes', async () => {
    const f = await readyTakeInFixture();
    f.edges[`${BASE}..${TURN_HEAD}`] = { ...f.edges[`${BASE}..${TURN_HEAD}`]!, paths: [...FROM_TURN, ...OWN] };
    f.edges[`${HEAD}..${MERGED}`] = { ...f.edges[`${HEAD}..${MERGED}`]!, paths: [...FROM_TURN, ...OWN] };

    const moved = await submit(f.ctx, f.author.id, f.task.id, {
      summary: `Merged ${f.lineBranch} with overlapping logic/totals.ts.`,
      evidence: 'Resolved overlap in logic/totals.ts; local vitest passed.',
      review: { baseCommit: TURN_HEAD },
    });
    expect(moved.task).toMatchObject({ status: 'open', assigneeAgentId: f.tester.id });
    expect(moved.wakes).toMatchObject([{ agentId: f.tester.id, taskId: f.task.id, why: 'assigned' }]);

    const atTests = (await f.detail(f.task.id)).echelons;
    expect(atTests).toMatchObject({ phase: 'active', stage: 'tests', ownerAgentId: f.tester.id });
    expect(atTests.candidateId).not.toBe(f.initialReady.candidateId);
    expect(atTests.stages.find(s => s.stage === 'review')?.status).toBe('complete');
    expect(atTests.stages.find(s => s.stage === 'tests')).toMatchObject({ status: 'active', ownerAgentId: f.tester.id, inputCandidateId: atTests.candidateId });

    await expect(report(f.ctx, f.head.id, f.task.id, {
      done: true, summary: 'Too early.', acceptance: { candidateId: atTests.candidateId!, revision: atTests.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 403, message: expect.stringContaining('Only the current Tests owner can verify this candidate.') as unknown });

    await report(f.ctx, f.tester.id, f.task.id, verified(atTests));
    const readyAgain = (await f.detail(f.task.id)).echelons;
    expect(readyAgain).toMatchObject({ phase: 'ready', candidateId: atTests.candidateId });

    f.heads[f.lineBranch] = MERGED;
    const accepted = await report(f.ctx, f.head.id, f.task.id, {
      done: true,
      summary: `Fast-forwarded ${f.lineBranch} to ${MERGED} after Tests.`,
      acceptance: { candidateId: readyAgain.candidateId!, revision: readyAgain.revision, integrationCommit: MERGED },
    });
    expect(accepted.task).toMatchObject({ status: 'done', turnId: f.turnId });

    /* When no eligible Tests owner is available, an overlapping take-in waits at Tests and wakes the head. */
    const waiting = await readyTakeInFixture();
    waiting.edges[`${BASE}..${TURN_HEAD}`] = { ...waiting.edges[`${BASE}..${TURN_HEAD}`]!, paths: [...FROM_TURN, ...OWN] };
    waiting.edges[`${HEAD}..${MERGED}`] = { ...waiting.edges[`${HEAD}..${MERGED}`]!, paths: [...FROM_TURN, ...OWN] };
    await waiting.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, waiting.tester.id));
    const parked = await submit(waiting.ctx, waiting.author.id, waiting.task.id, {
      summary: 'Overlapping merge while tester is off.', evidence: 'Local vitest passed.', review: { baseCommit: TURN_HEAD },
    });
    expect(parked.task).toMatchObject({ status: 'waiting', assigneeAgentId: null });
    expect(parked.wakes).toMatchObject([{ agentId: waiting.head.id, taskId: waiting.task.id, why: 'blocked' }]);
    expect((await waiting.detail(waiting.task.id)).echelons).toMatchObject({ phase: 'waiting', stage: 'tests' });
  });

  it('sends a take-in that keeps the candidate version of a task file the line also changed back to Tests', async () => {
    /* The line changed logic/totals.ts too, and the merge (as with git merge -s ours) kept the candidate's version of it. */
    const f = await readyTakeInFixture();
    f.edges[`${BASE}..${TURN_HEAD}`] = { ...f.edges[`${BASE}..${TURN_HEAD}`]!, paths: [...FROM_TURN, ...OWN] };

    const moved = await submit(f.ctx, f.author.id, f.task.id, {
      summary: `Merged ${f.lineBranch} keeping our logic/totals.ts.`, evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    expect(moved.task).toMatchObject({ status: 'open', assigneeAgentId: f.tester.id });
    const detail = await f.detail(f.task.id);
    expect(detail.echelons).toMatchObject({ phase: 'active', stage: 'tests', ownerAgentId: f.tester.id });
    expect(detail.log.findLast(e => e.kind === 'submitted')?.data).toMatchObject({ touchedTaskPaths: OWN });
  });

  it.each(['author', 'head'] as const)('refuses a take-in by the %s that changes the task files on a line no turn release checks, as it needs a fresh Review (#2474)', async submitter => {
    const f = await readyTakeInFixture({ inTurn: false });
    f.edges[`${BASE}..${TURN_HEAD}`] = { ...f.edges[`${BASE}..${TURN_HEAD}`]!, paths: [...FROM_TURN, ...OWN] };
    f.edges[`${HEAD}..${MERGED}`] = { ...f.edges[`${HEAD}..${MERGED}`]!, paths: [...FROM_TURN, ...OWN] };
    const submitted = (await f.detail(f.task.id)).log.filter(e => e.kind === 'submitted').length;

    await expect(submit(f.ctx, submitter === 'author' ? f.author.id : f.head.id, f.task.id, {
      summary: 'Merged main with an overlapping logic/totals.ts.', evidence: 'Local vitest passed.', review: { baseCommit: TURN_HEAD },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining('fresh Review') as unknown });

    const after = await f.detail(f.task.id);
    expect(after.echelons).toMatchObject({ phase: 'ready', candidateId: f.initialReady.candidateId });
    expect(after.log.filter(e => e.kind === 'submitted')).toHaveLength(submitted);
    expect((await loadTask(f.db, f.task.id)).assigneeAgentId).toBe(f.head.id);
  });

  it('handles a 300-file capped comparison via whole trees and fails closed when a tree is incomplete', async () => {
    const LINE = Array.from({ length: 301 }, (_, i) => `logic/turn/${i}.ts`);
    const blob = (path: string, c: string) => ({ path, type: 'blob', mode: '100644', sha: c.repeat(40) });
    const treeOf = (line: string, own: string) => [...LINE.map(p => blob(p, line)), blob('logic/totals.ts', own)];

    const clean = await readyTakeInFixture();
    clean.edges[`${BASE}..${TURN_HEAD}`] = { ...clean.edges[`${BASE}..${TURN_HEAD}`]!, paths: CAPPED };
    clean.edges[`${HEAD}..${MERGED}`] = { ...clean.edges[`${HEAD}..${MERGED}`]!, paths: CAPPED };
    const cleanTrees: Record<string, ReturnType<typeof treeOf>> = {
      [BASE]: treeOf('0', '0'), [HEAD]: treeOf('0', '1'), [TURN_HEAD]: treeOf('2', '0'), [MERGED]: treeOf('2', '1'),
    };
    const serveTrees = (map: typeof cleanTrees, override?: (sha: string) => Awaited<ReturnType<TreeReader>> | null): TreeReader =>
      async (_repo, sha) => override?.(sha) ?? (map[sha] ? { complete: true, paths: map[sha]!.map(e => e.path), entries: map[sha] } : { complete: false, reason: 'tree-unavailable' });

    clean.ctx.readTree = serveTrees(cleanTrees);
    await submit(clean.ctx, clean.author.id, clean.task.id, { summary: 'Large clean take-in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD } });
    expect((await clean.detail(clean.task.id)).echelons).toMatchObject({ phase: 'ready', candidateId: clean.initialReady.candidateId });

    const overlap = await readyTakeInFixture();
    overlap.edges[`${BASE}..${TURN_HEAD}`] = { ...overlap.edges[`${BASE}..${TURN_HEAD}`]!, paths: CAPPED };
    overlap.edges[`${HEAD}..${MERGED}`] = { ...overlap.edges[`${HEAD}..${MERGED}`]!, paths: CAPPED };
    overlap.ctx.readTree = serveTrees({ [BASE]: treeOf('0', '0'), [HEAD]: treeOf('0', '1'), [TURN_HEAD]: treeOf('2', '2'), [MERGED]: treeOf('2', '3') });
    await submit(overlap.ctx, overlap.author.id, overlap.task.id, { summary: 'Large overlapping take-in.', evidence: 'Tests.', review: { baseCommit: TURN_HEAD } });
    expect((await overlap.detail(overlap.task.id)).echelons).toMatchObject({ phase: 'active', stage: 'tests' });

    /* The line changed logic/totals.ts as well, and the merge tree kept the candidate's version of it. */
    const ours = await readyTakeInFixture();
    ours.edges[`${BASE}..${TURN_HEAD}`] = { ...ours.edges[`${BASE}..${TURN_HEAD}`]!, paths: CAPPED };
    ours.edges[`${HEAD}..${MERGED}`] = { ...ours.edges[`${HEAD}..${MERGED}`]!, paths: CAPPED };
    ours.ctx.readTree = serveTrees({ [BASE]: treeOf('0', '0'), [HEAD]: treeOf('0', '1'), [TURN_HEAD]: treeOf('2', '2'), [MERGED]: treeOf('2', '1') });
    await submit(ours.ctx, ours.author.id, ours.task.id, { summary: 'Large take-in keeping our totals.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD } });
    expect((await ours.detail(ours.task.id)).echelons).toMatchObject({ phase: 'active', stage: 'tests' });

    const unread = await readyTakeInFixture();
    unread.edges[`${BASE}..${TURN_HEAD}`] = { ...unread.edges[`${BASE}..${TURN_HEAD}`]!, paths: CAPPED };
    unread.edges[`${HEAD}..${MERGED}`] = { ...unread.edges[`${HEAD}..${MERGED}`]!, paths: CAPPED };
    unread.ctx.readTree = serveTrees(cleanTrees, sha => sha === MERGED ? { complete: false, reason: 'incomplete-tree' } : null);
    await expect(submit(unread.ctx, unread.author.id, unread.task.id, { summary: 'Unread tree.', evidence: 'Checks.', review: { baseCommit: TURN_HEAD } }))
      .rejects.toMatchObject({ status: 409, message: expect.stringContaining(MERGED) as unknown });
  });

  it('refuses accepting a turn-bound ready take-in on another turn, into main or via a patch, and names the merge commit when the turn closes mid-acceptance', async () => {
    /* H1: a readyTakeIn recorded for turn-N cannot be accepted on turn-(N+1), even if turn-(N+1) holds the merge. */
    const nextTurn = await readyTakeInFixture();
    await submit(nextTurn.ctx, nextTurn.author.id, nextTurn.task.id, {
      summary: 'Took turn-N in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    const [closedTurn] = await nextTurn.db.update(turns).set({ status: 'closed', version: 'v0.1.0', commit: TURN_HEAD, closedAt: new Date() })
      .where(eq(turns.id, nextTurn.turnId!)).returning();
    const [openedTurn] = await nextTurn.db.insert(turns).values({
      companyId: nextTurn.task.companyId, departmentId: nextTurn.task.departmentId!,
      number: closedTurn!.number + 1, goal: 'Next turn.', status: 'open', openedAt: new Date(),
    }).returning();
    const nextBranch = `turn-${openedTurn!.number}`;
    nextTurn.heads[nextBranch] = MERGED_2;
    nextTurn.edges[`${MERGED}..${MERGED_2}`] = { paths: [], commits: [{ sha: MERGED_2, parents: [TURN_LATER, MERGED] }] };
    const readyNext = (await nextTurn.detail(nextTurn.task.id)).echelons;
    await expect(report(nextTurn.ctx, nextTurn.head.id, nextTurn.task.id, {
      done: true, summary: 'Wrong turn.', acceptance: { candidateId: readyNext.candidateId!, revision: readyNext.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`merged ${nextTurn.lineBranch}, not ${nextBranch}`) as unknown });

    /* intoPatch cannot bypass a standing readyTakeIn recorded for turn-N. */
    const patched = await readyTakeInFixture();
    await submit(patched.ctx, patched.author.id, patched.task.id, {
      summary: 'Took turn in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    const [priorTurn] = await patched.db.insert(turns).values({
      companyId: patched.task.companyId, departmentId: patched.task.departmentId!,
      number: 99, goal: 'Released turn.', status: 'closed', version: 'v0.1.0', commit: BASE, openedAt: new Date(), closedAt: new Date(),
    }).returning();
    await patched.db.insert(turnReleases).values({
      companyId: patched.task.companyId, turnId: priorTurn!.id, commit: EXTRA, baseCommitSha: BASE,
      ciState: 'green', ciChecks: 4, covered: true, uncovered: [],
      tasks: [{ taskId: patched.task.id, number: patched.task.number, commit: HEAD, verdicts: [] }],
    });
    patched.heads.main = EXTRA;
    patched.edges[`${HEAD}..${EXTRA}`] = { paths: [], commits: [{ sha: EXTRA, parents: [BASE, HEAD] }] };
    patched.edges[`${EXTRA}..${EXTRA}`] = { paths: [], commits: [] };
    const readyPatched = (await patched.detail(patched.task.id)).echelons;
    await expect(report(patched.ctx, patched.head.id, patched.task.id, {
      done: true, summary: 'Bypass via patch.', acceptance: { candidateId: readyPatched.candidateId!, revision: readyPatched.revision, integrationCommit: EXTRA },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(MERGED) as unknown });

    /* intoMain refuses a readyTakeIn recorded for turn-N. */
    const movedToMain = await readyTakeInFixture();
    await submit(movedToMain.ctx, movedToMain.author.id, movedToMain.task.id, {
      summary: 'Took turn in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    const [subdept] = await movedToMain.db.insert(departments).values({
      companyId: movedToMain.task.companyId, parentId: movedToMain.task.departmentId!,
      roleCode: 'DEV', repoUrl: 'https://github.com/acme/app.git',
    }).returning();
    await movedToMain.db.update(tasks).set({ productId: subdept!.id, turnId: null }).where(eq(tasks.id, movedToMain.task.id));
    movedToMain.heads.main = MERGED;
    const readyMain = (await movedToMain.detail(movedToMain.task.id)).echelons;
    await expect(report(movedToMain.ctx, movedToMain.head.id, movedToMain.task.id, {
      done: true, summary: 'Into main with turn take-in.', acceptance: { candidateId: readyMain.candidateId!, revision: readyMain.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`merged ${movedToMain.lineBranch}, not main`) as unknown });

    /* requireStillBrought passes integration.commit (MERGED, not HEAD) to requireSameTurn when the turn closes mid-acceptance. */
    const raced = await readyTakeInFixture();
    await submit(raced.ctx, raced.author.id, raced.task.id, {
      summary: 'Took turn in.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
    });
    const readyRaced = (await raced.detail(raced.task.id)).echelons;
    /* Before fast-forwarding turn-N (still at TURN_HEAD) or when turn-N moved ahead to TURN_LATER, acceptance refuses with the exact step. */
    await expect(report(raced.ctx, raced.head.id, raced.task.id, {
      done: true, summary: 'Not yet fast-forwarded.', acceptance: { candidateId: readyRaced.candidateId!, revision: readyRaced.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`fast-forward ${raced.lineBranch} to ${MERGED} first`) as unknown });

    raced.heads[raced.lineBranch] = TURN_LATER;
    await expect(report(raced.ctx, raced.head.id, raced.task.id, {
      done: true, summary: 'Turn moved ahead again.', acceptance: { candidateId: readyRaced.candidateId!, revision: readyRaced.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`${MERGED} does not hold ${TURN_LATER}`) as unknown });

    const savedInclusion = raced.edges[`${HEAD}..${MERGED}`]!;
    delete raced.edges[`${HEAD}..${MERGED}`];
    await expect(report(raced.ctx, raced.head.id, raced.task.id, {
      done: true, summary: 'Unreadable candidate inclusion.', acceptance: { candidateId: readyRaced.candidateId!, revision: readyRaced.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`${MERGED} does not hold the candidate ${HEAD}`) as unknown });
    raced.edges[`${HEAD}..${MERGED}`] = savedInclusion;

    raced.heads[raced.lineBranch] = MERGED;
    const [racedTurn] = await raced.db.select().from(turns).where(eq(turns.id, raced.turnId!));
    const baseReadCommit = raced.ctx.readCommit!;
    let rotated = false;
    raced.ctx.readCommit = async (repo, want, timeout) => {
      const res = await baseReadCommit(repo, want, timeout);
      if (!rotated && 'branch' in want && want.branch === raced.lineBranch) {
        rotated = true;
        const [closed] = await raced.db.update(turns).set({ status: 'closed', version: 'v0.1.0', commit: TURN_HEAD, closedAt: new Date() })
          .where(eq(turns.id, raced.turnId!)).returning();
        await raced.db.insert(turns).values({
          companyId: raced.task.companyId, departmentId: raced.task.departmentId!,
          number: closed!.number + 1, goal: 'Next turn.', status: 'open', openedAt: new Date(),
        });
      }
      return res;
    };
    await expect(report(raced.ctx, raced.head.id, raced.task.id, {
      done: true, summary: 'Turn closed mid-report.', acceptance: { candidateId: readyRaced.candidateId!, revision: readyRaced.revision, integrationCommit: MERGED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(`fast-forward turn-${racedTurn!.number + 1} to ${MERGED}`) as unknown });
  });

  it('leaves a ready take-in merge uncovered in release_turn when its first parent is not the candidate or a checker is switched off', async () => {
    const f = await readyTakeInFixture({ riskClass: 'security' });
    const other = (await f.create({ paths: FROM_TURN })).task;
    f.heads[`task-${other.number}`] = TURN_HEAD;
    f.edges[`${BASE}..${TURN_HEAD}`] = { paths: FROM_TURN, commits: [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }] };
    await submit(f.ctx, f.author.id, other.id, { summary: 'Rates.', evidence: 'Checks pass.', review: { baseCommit: BASE } });
    await verdict(f.ctx, f.reviewer.id, other.id, { pass: true, comment: 'OK.', reviewedCommit: TURN_HEAD });
    const otherAtTests = (await f.detail(other.id)).echelons;
    await report(f.ctx, f.tester.id, other.id, verified(otherAtTests));
    const otherReady = (await f.detail(other.id)).echelons;
    await report(f.ctx, f.head.id, other.id, {
      done: true, summary: 'Accepted into turn.',
      acceptance: { candidateId: otherReady.candidateId!, revision: otherReady.revision, integrationCommit: TURN_HEAD },
    });

    await submit(f.ctx, f.head.id, f.task.id, {
      summary: `Took ${f.lineBranch} (${TURN_HEAD}) into ${f.branchName}.`,
      evidence: 'tsc --noEmit && eslint: exit 0',
      review: { baseCommit: TURN_HEAD },
    });
    const ready = (await f.detail(f.task.id)).echelons;
    f.heads[f.lineBranch] = MERGED;
    await report(f.ctx, f.head.id, f.task.id, {
      done: true, summary: `Fast-forwarded ${f.lineBranch} to ${MERGED}.`,
      acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED },
    });

    await f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
    await f.db.update(departments).set({ autonomousRelease: true }).where(eq(departments.id, f.task.departmentId!));
    f.ctx.readCi = async () => ({ state: 'green', checks: 4 });
    const releaseTask = (await createTask(f.ctx, { agentId: f.head.id }, {
      title: 'Release turn', brief: 'Release.', body: 'Release.',
      departmentId: f.task.departmentId!, assigneeAgentId: f.head.id, executor: false, resultKind: 'coordination', small: true, riskClass: 'none',
    })).task;

    /* Wrong first parent on the takeInMerges commit: every parent commit is covered, yet validTakeInStep rejects MERGED. */
    f.edges[`${BASE}..${MERGED}`] = {
      paths: [...OWN, ...FROM_TURN],
      commits: [{ sha: HEAD, parents: [BASE] }, { sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, { sha: MERGED, parents: [TURN_HEAD, HEAD] }],
    };
    await expect(recordRelease(f.ctx, f.head.id, f.task.companyId, { task: releaseTask.number, commit: MERGED }))
      .rejects.toMatchObject({ status: 403, message: expect.stringContaining(`${MERGED} is a merge made outside every checked candidate.`) as unknown });

    /* Valid parents, but a checker of the task is switched off (checkersLive === false): resultReadyMerges leaves MERGED uncovered. */
    f.edges[`${BASE}..${MERGED}`] = {
      paths: [...OWN, ...FROM_TURN],
      commits: [{ sha: HEAD, parents: [BASE] }, { sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, { sha: MERGED, parents: [HEAD, TURN_HEAD] }],
    };
    await f.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, f.security.id));
    await expect(recordRelease(f.ctx, f.head.id, f.task.companyId, { task: releaseTask.number, commit: MERGED }))
      .rejects.toMatchObject({ status: 403, message: expect.stringMatching(new RegExp(`#${f.task.number}[\\s\\S]*${MERGED}`)) as unknown });
  });

  it('covers both merges of a chained ready take-in at release_turn, each step on the one before it', async () => {
    const f = await readyTakeInFixture({ riskClass: 'security' });
    await submit(f.ctx, f.head.id, f.task.id, {
      summary: `Took ${f.lineBranch} (${TURN_HEAD}) into ${f.branchName}.`, evidence: 'tsc --noEmit && eslint: exit 0', review: { baseCommit: TURN_HEAD },
    });

    /* Another checked task brought TURN_OLD..TURN_LATER into the turn after the first take-in. */
    const laterTurnCommits = [{ sha: TURN_OLD, parents: [BASE] }, { sha: TURN_HEAD, parents: [TURN_OLD] }, { sha: TURN_LATER, parents: [TURN_HEAD] }];
    const other = (await f.create({ paths: FROM_TURN })).task;
    f.heads[`task-${other.number}`] = TURN_LATER;
    f.edges[`${BASE}..${TURN_LATER}`] = { paths: FROM_TURN, commits: laterTurnCommits };
    f.edges[`${TURN_LATER}..${TURN_LATER}`] = { paths: [], commits: [] };
    await submit(f.ctx, f.author.id, other.id, { summary: 'Rates.', evidence: 'Checks pass.', review: { baseCommit: BASE } });
    await verdict(f.ctx, f.reviewer.id, other.id, { pass: true, comment: 'OK.', reviewedCommit: TURN_LATER });
    await report(f.ctx, f.tester.id, other.id, verified((await f.detail(other.id)).echelons));
    const otherReady = (await f.detail(other.id)).echelons;
    f.heads[f.lineBranch] = TURN_LATER;
    await report(f.ctx, f.head.id, other.id, {
      done: true, summary: 'Accepted into turn.', acceptance: { candidateId: otherReady.candidateId!, revision: otherReady.revision, integrationCommit: TURN_LATER },
    });

    const firstMerge = { sha: MERGED, parents: [HEAD, TURN_HEAD] };
    const secondMerge = { sha: MERGED_2, parents: [MERGED, TURN_LATER] };
    f.heads[f.branchName] = MERGED_2;
    f.edges[`${TURN_HEAD}..${TURN_LATER}`] = { paths: FROM_TURN, commits: [{ sha: TURN_LATER, parents: [TURN_HEAD] }] };
    f.edges[`${TURN_LATER}..${MERGED_2}`] = { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }, firstMerge, secondMerge] };
    f.edges[`${MERGED}..${MERGED_2}`] = { paths: FROM_TURN, commits: [{ sha: TURN_LATER, parents: [TURN_HEAD] }, secondMerge] };
    f.edges[`${HEAD}..${MERGED_2}`] = { paths: FROM_TURN, commits: [...laterTurnCommits, firstMerge, secondMerge] };
    await submit(f.ctx, f.head.id, f.task.id, {
      summary: `Took ${f.lineBranch} (${TURN_LATER}) into ${f.branchName} again.`, evidence: 'tsc --noEmit && eslint: exit 0', review: { baseCommit: TURN_LATER },
    });
    const ready = (await f.detail(f.task.id)).echelons;
    f.heads[f.lineBranch] = MERGED_2;
    await report(f.ctx, f.head.id, f.task.id, {
      done: true, summary: `Fast-forwarded ${f.lineBranch} to ${MERGED_2}.`, acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED_2 },
    });

    await f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
    await f.db.update(departments).set({ autonomousRelease: true }).where(eq(departments.id, f.task.departmentId!));
    f.ctx.readCi = async () => ({ state: 'green', checks: 4 });
    const releaseTask = (await createTask(f.ctx, { agentId: f.head.id }, {
      title: 'Release turn', brief: 'Release.', body: 'Release.',
      departmentId: f.task.departmentId!, assigneeAgentId: f.head.id, executor: false, resultKind: 'coordination', small: true, riskClass: 'none',
    })).task;
    f.edges[`${BASE}..${MERGED_2}`] = { paths: [...OWN, ...FROM_TURN], commits: [{ sha: HEAD, parents: [BASE] }, ...laterTurnCommits, firstMerge, secondMerge] };

    const released = await recordRelease(f.ctx, f.head.id, f.task.companyId, { task: releaseTask.number, commit: MERGED_2 });
    expect(released).toMatchObject({ commit: MERGED_2, covered: true, uncovered: [] });
  });
});

async function fProductTakeIn(f: Awaited<ReturnType<typeof readyTakeInFixture>>) {
  await f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
  await submit(f.ctx, f.author.id, f.task.id, {
    summary: 'Merged main into product branch.', evidence: 'tsc && eslint exit 0', review: { baseCommit: TURN_HEAD },
  });
  const ready = (await f.detail(f.task.id)).echelons;
  expect(ready.phase).toBe('ready');
  f.heads.main = MERGED;
  const asked = await ask(f.ctx, f.head.id, f.task.id, { kind: 'approval', text: 'Approve main integration.', commit: MERGED });
  await answer(f.ctx, { personId: f.claude.ownerPersonId }, asked.request.id, { approve: true });
  const done = await report(f.ctx, f.head.id, f.task.id, {
    done: true, summary: 'Integrated to main.', acceptance: { candidateId: ready.candidateId!, revision: ready.revision, integrationCommit: MERGED },
  });
  expect(done.task).toMatchObject({ status: 'done', turnId: null });
  expect((await loadTask(f.db, f.task.id)).status).toBe('done');
}
