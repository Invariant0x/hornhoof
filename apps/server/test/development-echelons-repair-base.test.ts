import { and, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { departments, turns } from '../src/db/schema.js';
import { report, submit, verdict } from '../src/modules/tasks/engine.js';
import type { CompareResult } from '../src/modules/testruns/compare.js';
import { BASE, HEAD, fixture } from './development-echelons-fixture.js';
import { verified } from './development-echelons-verification.js';
import { echelonsTurn } from './helpers.js';

const OLDER_BASE = '0'.repeat(40);
const MAIN_NEW = 'd'.repeat(40);
const TURN_MID = '6'.repeat(40);
const TURN_NEW = '7'.repeat(40);
const MERGE = 'c'.repeat(40);
const REPAIRED = 'e'.repeat(40);
const UNRELEASED = '9'.repeat(40);
const ROGUE = '5'.repeat(40);

const OWN = ['logic/totals.ts'];
const OWN_REPAIR = ['logic/totals.ts', 'test/totals.test.ts'];
const MAIN_106 = Array.from({ length: 106 }, (_, i) => `apps/other/file-${i}.ts`);

type Edge = { paths: string[] | 'capped'; commits: { sha: string; parents: string[] }[] };

async function repairOnMovedLine(stage: 'development' | 'review' | 'security' = 'development') {
  const f = await fixture({ riskClass: 'security' });
  const [turn] = await f.db.select().from(turns).where(and(eq(turns.departmentId, f.task.departmentId!), eq(turns.status, 'open')));
  const turnBranch = `turn-${turn!.number}`;

  /* Initial submission on BASE, before main moved to MAIN_NEW. */
  await submit(f.ctx, f.author.id, f.task.id, { summary: 'Initial totals.', evidence: 'Focused checks.', review: { baseCommit: BASE } });
  if (stage === 'development') {
    await verdict(f.ctx, f.reviewer.id, f.task.id, { pass: true, comment: 'Reviewed.', reviewedCommit: HEAD });
    await verdict(f.ctx, f.security.id, f.task.id, { pass: true, comment: 'Security OK.', reviewedCommit: HEAD });
    const atTests = (await f.detail()).echelons;
    await report(f.ctx, f.tester.id, f.task.id, {
      done: false,
      summary: 'Needs source adaptation.',
      verification: { candidateId: atTests.candidateId!, revision: atTests.revision, delta: 'logic/totals.ts: adapt to new API.' },
    });
  } else if (stage === 'review') {
    await verdict(f.ctx, f.reviewer.id, f.task.id, { pass: false, comment: 'Fixing in Review.', reviewedCommit: HEAD });
  } else {
    await verdict(f.ctx, f.reviewer.id, f.task.id, { pass: true, comment: 'Reviewed.', reviewedCommit: HEAD });
    await verdict(f.ctx, f.security.id, f.task.id, { pass: false, comment: 'Fixing in Security.', reviewedCommit: HEAD });
  }

  const before = (await f.detail()).echelons;
  const heads: Record<string, string> = { main: MAIN_NEW, [turnBranch]: TURN_NEW, 'task-1': REPAIRED };

  const mainCommits = [{ sha: MAIN_NEW, parents: [BASE] }];
  const turnCommits = [...mainCommits, { sha: TURN_MID, parents: [MAIN_NEW] }, { sha: TURN_NEW, parents: [TURN_MID] }];
  const mergeMain = { sha: MERGE, parents: [HEAD, MAIN_NEW] };
  const repairCommit = { sha: REPAIRED, parents: [MERGE] };

  const edges: Record<string, Edge> = {
    [`${OLDER_BASE}..${BASE}`]: { paths: ['init.ts'], commits: [{ sha: BASE, parents: [OLDER_BASE] }] },
    [`${BASE}..${BASE}`]: { paths: [], commits: [] },
    [`${MAIN_NEW}..${MAIN_NEW}`]: { paths: [], commits: [] },
    [`${TURN_NEW}..${TURN_NEW}`]: { paths: [], commits: [] },
    [`${BASE}..${MAIN_NEW}`]: { paths: MAIN_106, commits: mainCommits },
    [`${BASE}..${TURN_MID}`]: { paths: MAIN_106, commits: [...mainCommits, { sha: TURN_MID, parents: [MAIN_NEW] }] },
    [`${BASE}..${TURN_NEW}`]: { paths: MAIN_106, commits: turnCommits },
    [`${MAIN_NEW}..${TURN_NEW}`]: { paths: ['turn/extra.ts'], commits: turnCommits.slice(1) },
    [`${TURN_MID}..${TURN_NEW}`]: { paths: ['turn/extra.ts'], commits: [{ sha: TURN_NEW, parents: [TURN_MID] }] },
    [`${BASE}..${HEAD}`]: { paths: OWN, commits: [{ sha: HEAD, parents: [BASE] }] },
    [`${BASE}..${REPAIRED}`]: { paths: [...MAIN_106, ...OWN_REPAIR], commits: [{ sha: HEAD, parents: [BASE] }, ...mainCommits, mergeMain, repairCommit] },
    [`${HEAD}..${REPAIRED}`]: { paths: [...MAIN_106, ...OWN_REPAIR], commits: [...mainCommits, mergeMain, repairCommit] },
    [`${MAIN_NEW}..${REPAIRED}`]: { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, mergeMain, repairCommit] },
  };

  f.ctx.readCommit = async (_repo, want) => {
    const branch = 'branch' in want ? want.branch : 'task-1';
    const sha = heads[branch];
    return sha ? { branch, commitSha: sha } : { problem: `The repository has no branch ${branch}.`, missing: true };
  };
  f.ctx.readCompare = async (_repo, refs): Promise<CompareResult> => {
    const edge = edges[`${refs.base}..${refs.head}`];
    if (!edge) return { complete: false, reason: 'not-an-ancestor' };
    if (edge.paths === 'capped') {
      return { complete: false, reason: 'too-many-files', lineage: { baseSha: refs.base, headSha: refs.head, commits: edge.commits } };
    }
    return { complete: true, baseSha: refs.base, headSha: refs.head, paths: edge.paths, diff: '@@ -1 +1 @@\n-old\n+new', commits: edge.commits };
  };

  return { ...f, turnBranch, before, heads, edges };
}

describe('submitting a candidate after merging a newer main or turn commit (#2281)', () => {
  it('advances baseCommit to merged main on Development rework (#2309 / #2218 / #2198 shape), evaluates scope from the new base, and requires Review and Security again', async () => {
    const f = await repairOnMovedLine('development');
    /* Against the original BASE, the 106 files from main exceed the task scope. */
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Old base.', evidence: 'Checks.', review: { baseCommit: BASE },
    })).rejects.toMatchObject({ status: 403 });

    const moved = await submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Merged origin/main and adapted logic/totals.ts.',
      evidence: 'check:author against MAIN_NEW: exit 0',
      review: { baseCommit: MAIN_NEW },
    });
    expect(moved.task).toMatchObject({ status: 'review', assigneeAgentId: f.reviewer.id });

    const detail = await f.detail();
    expect(detail.echelons).toMatchObject({ stage: 'review', phase: 'active', ownerAgentId: f.reviewer.id });
    expect(detail.echelons.stages.find(s => s.stage === 'security')?.status).toBe('pending');
    expect(detail.echelons.stages.find(s => s.stage === 'tests')?.status).toBe('pending');
    expect(detail.log.findLast(e => e.kind === 'submitted')?.data).toMatchObject({
      candidate: {
        id: detail.echelons.candidateId,
        parentId: f.before.candidateId,
        baseCommit: MAIN_NEW,
        commit: REPAIRED,
        branch: 'task-1',
        paths: OWN_REPAIR,
      },
      tookMain: { from: BASE, to: MAIN_NEW },
    });

    await verdict(f.ctx, f.reviewer.id, f.task.id, { pass: true, comment: 'Reviewed.', reviewedCommit: REPAIRED });
    await verdict(f.ctx, f.security.id, f.task.id, { pass: true, comment: 'Security OK.', reviewedCommit: REPAIRED });
    const atTests = (await f.detail()).echelons;
    await report(f.ctx, f.tester.id, f.task.id, verified(atTests));
    expect((await f.detail()).echelons).toMatchObject({ phase: 'ready', candidateId: detail.echelons.candidateId });
  });

  it('advances baseCommit to an ancestor of the open turn branch even when main moved more than 300 files', async () => {
    const f = await repairOnMovedLine('development');
    const mergeTurn = { sha: MERGE, parents: [HEAD, TURN_MID] };
    const repairCommit = { sha: REPAIRED, parents: [MERGE] };
    f.edges[`${BASE}..${TURN_MID}`] = { paths: 'capped', commits: f.edges[`${BASE}..${TURN_MID}`]!.commits };
    f.edges[`${HEAD}..${REPAIRED}`] = { paths: 'capped', commits: [...f.edges[`${BASE}..${TURN_MID}`]!.commits, mergeTurn, repairCommit] };
    f.edges[`${TURN_MID}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, mergeTurn, repairCommit] };

    await submit(f.ctx, f.author.id, f.task.id, {
      summary: `Merged ${f.turnBranch} at ${TURN_MID} and fixed totals.`,
      evidence: 'check:author exit 0',
      review: { baseCommit: TURN_MID },
    });
    const submitted = (await f.detail()).log.findLast(e => e.kind === 'submitted')?.data;
    expect(submitted).toMatchObject({
      candidate: { baseCommit: TURN_MID, commit: REPAIRED, paths: OWN_REPAIR },
      tookTurn: { branch: f.turnBranch, from: BASE, to: TURN_MID },
    });
  });

  it.each(['review', 'security'] as const)('lets %s advance baseCommit when repairing a candidate on top of fresh main', async stage => {
    const f = await repairOnMovedLine(stage);
    const actor = stage === 'review' ? f.reviewer.id : f.security.id;
    const expectedNext = stage === 'review' ? 'security' : 'tests';

    await submit(f.ctx, actor, f.task.id, {
      summary: `Merged origin/main and repaired in ${stage}.`,
      evidence: 'check:author exit 0',
      review: { baseCommit: MAIN_NEW },
    });
    const detail = await f.detail();
    expect(detail.echelons).toMatchObject({ stage: expectedNext, phase: 'active' });
    expect(detail.log.findLast(e => e.kind === 'submitted')?.data).toMatchObject({
      candidate: { parentId: f.before.candidateId, baseCommit: MAIN_NEW, commit: REPAIRED, paths: OWN_REPAIR },
      tookMain: { from: BASE, to: MAIN_NEW },
    });
  });

  it('refuses a merged base commit that neither origin/main nor the open turn branch holds', async () => {
    const f = await repairOnMovedLine('development');
    const mergeUnreleased = { sha: MERGE, parents: [HEAD, UNRELEASED] };
    const repairCommit = { sha: REPAIRED, parents: [MERGE] };
    f.edges[`${BASE}..${UNRELEASED}`] = { paths: MAIN_106, commits: [{ sha: UNRELEASED, parents: [BASE] }] };
    f.edges[`${UNRELEASED}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, mergeUnreleased, repairCommit] };
    f.edges[`${HEAD}..${REPAIRED}`] = { paths: [...MAIN_106, ...OWN_REPAIR], commits: [{ sha: UNRELEASED, parents: [BASE] }, mergeUnreleased, repairCommit] };

    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Merged unreviewed branch.', evidence: 'Checks.', review: { baseCommit: UNRELEASED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(UNRELEASED) as unknown });

    /* Another department's turn branch is not a valid line for this task either. */
    const [otherDept] = await f.db.insert(departments).values({ companyId: f.task.companyId, templateKey: 'development', roleCode: 'DEV', repoUrl: 'https://github.com/acme/shop.git' }).returning();
    const otherTurn = await echelonsTurn(f.db, f.task.companyId);
    expect(otherTurn.departmentId).toBe(otherDept!.id);
    f.heads[`turn-${otherTurn.number}`] = UNRELEASED;
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Other department turn.', evidence: 'Checks.', review: { baseCommit: UNRELEASED },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(UNRELEASED) as unknown });
    expect((await f.detail()).echelons).toEqual(f.before);
  });

  it('refuses moving baseCommit backwards or to a line that does not hold the prior base, dropping the prior commit, or changing branch', async () => {
    const f = await repairOnMovedLine('development');
    f.edges[`${OLDER_BASE}..${MAIN_NEW}`] = { paths: MAIN_106, commits: [{ sha: BASE, parents: [OLDER_BASE] }, { sha: MAIN_NEW, parents: [BASE] }] };
    f.edges[`${OLDER_BASE}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: BASE, parents: [OLDER_BASE] }, { sha: HEAD, parents: [BASE] }, { sha: MERGE, parents: [HEAD, MAIN_NEW] }, { sha: REPAIRED, parents: [MERGE] }] };
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Moved base backwards.', evidence: 'Checks.', review: { baseCommit: OLDER_BASE },
    })).rejects.toMatchObject({ status: 409, message: `${OLDER_BASE} does not hold the original candidate base ${BASE}.` });

    /* The other branch exists and holds the same repair, so only the branch rule can refuse it. */
    f.heads['task-1-alt'] = REPAIRED;
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Changed branch.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW, branch: 'task-1-alt' },
    })).rejects.toMatchObject({ status: 409, message: 'A repair must keep the assigned branch task-1.' });

    delete f.edges[`${HEAD}..${REPAIRED}`];
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Dropped prior commit.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: 'The repair must include the assigned candidate commit.' });
    expect((await f.detail()).echelons).toEqual(f.before);
  });

  it('refuses a repair merge that pulls in an unreviewed side commit even when its paths look in-scope', async () => {
    const f = await repairOnMovedLine('development');
    const mergeMain = { sha: MERGE, parents: [HEAD, MAIN_NEW] };
    const rogueCommit = { sha: ROGUE, parents: [BASE] };
    const mergeRogue = { sha: REPAIRED, parents: [MERGE, ROGUE] };
    f.edges[`${HEAD}..${REPAIRED}`] = {
      paths: [...MAIN_106, ...OWN_REPAIR],
      commits: [{ sha: MAIN_NEW, parents: [BASE] }, mergeMain, rogueCommit, mergeRogue],
    };
    f.edges[`${MAIN_NEW}..${REPAIRED}`] = {
      paths: OWN_REPAIR,
      commits: [{ sha: HEAD, parents: [BASE] }, mergeMain, rogueCommit, mergeRogue],
    };

    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Smuggled side commit.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: expect.stringContaining(ROGUE) as unknown });
    expect((await f.detail()).echelons).toEqual(f.before);
  });

  it('enforces first-parent, second-parent, merge-presence, and missing-commit-list rules independently', async () => {
    const noMergeMsg = 'A repair must keep the assigned branch and original candidate base, or merge a newer main or turn commit into the candidate.';
    const mergeMain = { sha: MERGE, parents: [HEAD, MAIN_NEW] };

    /* 1. First-parent rule alone (after a valid merge): second commit descends from MAIN_NEW, not from ownAdded. */
    const f1 = await repairOnMovedLine('development');
    const detached = { sha: REPAIRED, parents: [MAIN_NEW] };
    f1.edges[`${HEAD}..${REPAIRED}`] = { paths: [...MAIN_106, ...OWN_REPAIR], commits: [{ sha: MAIN_NEW, parents: [BASE] }, mergeMain, detached] };
    f1.edges[`${MAIN_NEW}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, mergeMain, detached] };
    await expect(submit(f1.ctx, f1.author.id, f1.task.id, {
      summary: 'Detached first parent.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: `The repair includes unreviewed commit ${REPAIRED} outside the candidate and main.` });

    /* Octopus and parentless commits are also rejected by the parent arity rule. */
    for (const badParents of [[], [MERGE, MAIN_NEW, BASE]]) {
      const node = { sha: REPAIRED, parents: badParents };
      f1.edges[`${HEAD}..${REPAIRED}`] = { paths: [...MAIN_106, ...OWN_REPAIR], commits: [{ sha: MAIN_NEW, parents: [BASE] }, mergeMain, node] };
      f1.edges[`${MAIN_NEW}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, mergeMain, node] };
      await expect(submit(f1.ctx, f1.author.id, f1.task.id, {
        summary: 'Bad parent count.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
      })).rejects.toMatchObject({ status: 409, message: `The repair includes unreviewed commit ${REPAIRED} outside the candidate and main.` });
    }

    /* 2. Second-parent rule alone: ROGUE extends HEAD (so ownAdded has it), then REPAIRED merges ROGUE as second parent. */
    const f2 = await repairOnMovedLine('development');
    const ownSide = { sha: ROGUE, parents: [HEAD] };
    const mergeOwnSide = { sha: REPAIRED, parents: [MERGE, ROGUE] };
    f2.edges[`${HEAD}..${REPAIRED}`] = { paths: [...MAIN_106, ...OWN_REPAIR], commits: [{ sha: MAIN_NEW, parents: [BASE] }, ownSide, mergeMain, mergeOwnSide] };
    f2.edges[`${MAIN_NEW}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, ownSide, mergeMain, mergeOwnSide] };
    await expect(submit(f2.ctx, f2.author.id, f2.task.id, {
      summary: 'Second parent outside newBase.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: `The repair merges unreviewed commit ${ROGUE} that ${MAIN_NEW} on main does not hold.` });

    /* 3. Advancing baseCommit without any merge commit (single-parent commit on HEAD) or with missing commit list fails closed. */
    const f3 = await repairOnMovedLine('development');
    const plain = { sha: REPAIRED, parents: [HEAD] };
    f3.edges[`${HEAD}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [plain] };
    f3.edges[`${MAIN_NEW}..${REPAIRED}`] = { paths: OWN_REPAIR, commits: [{ sha: HEAD, parents: [BASE] }, plain] };
    await expect(submit(f3.ctx, f3.author.id, f3.task.id, {
      summary: 'No merge commit.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: noMergeMsg });

    const origCompare = f3.ctx.readCompare!;
    f3.ctx.readCompare = async (repo, refs) => {
      const res = await origCompare(repo, refs);
      return refs.base === HEAD && refs.head === REPAIRED && res.complete ? { ...res, commits: undefined } : res;
    };
    await expect(submit(f3.ctx, f3.author.id, f3.task.id, {
      summary: 'Missing commit list.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 409, message: noMergeMsg });
  });

  it('still refuses out-of-scope edits relative to the new base commit', async () => {
    const f = await repairOnMovedLine('development');
    f.edges[`${MAIN_NEW}..${REPAIRED}`] = { ...f.edges[`${MAIN_NEW}..${REPAIRED}`]!, paths: [...OWN_REPAIR, 'logic/unauthorized.ts'] };
    await expect(submit(f.ctx, f.author.id, f.task.id, {
      summary: 'Out of scope.', evidence: 'Checks.', review: { baseCommit: MAIN_NEW },
    })).rejects.toMatchObject({ status: 403, message: expect.stringContaining('logic/unauthorized.ts') as unknown });
  });
});
