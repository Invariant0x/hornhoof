import { eq, sql } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { approvalPolicies, departments, taskEvents, taskRoutes, tasks, turnReleases, turns, waitNotices } from '../src/db/schema.js';
import { loadTask, report, submit, verdict } from '../src/modules/tasks/engine.js';
import { BASE, HEAD } from './development-echelons-fixture.js';
import { verified } from './development-echelons-verification.js';
import { ownDatabases } from './helpers.js';
import { releasing } from './turn-release-fixture.js';
import { released } from './turn-tag-close-fixture.js';

ownDatabases();

/* The fix of a patch task, made on the release R of Turn N, and the version commit on top of it. */
const FIX = '8'.repeat(40);
const VERSIONED = '9'.repeat(40);
/* A commit no task brought, a merge of main into the release branch, the head of the open turn branch and a result of it. */
const STRAY = '7'.repeat(40);
const MERGE = 'd'.repeat(40);
const TURN_HEAD = 'e'.repeat(40);
const OPEN_WORK = 'f1'.repeat(20);

const BRANCH = 'release-1.7.1';
const VERSION_FILES = ['CHANGELOG.md', 'apps/web/package.json', 'package-lock.json', 'package.json'];

const json = (value: object) => `${JSON.stringify(value, null, 2)}\n`;
const changelog = (versions: string[]) => `# Changelog\n\nNewest releases come first.\n\n${versions.map(v => `## [${v}] - 2026-11-30\n\n### Fixed\n\n- Fixed in ${v}.\n`).join('\n')}`;

/* The files of the repository as its release script leaves them at a version. */
const filesAt = (version: string, log = changelog(version === '1.7.0' ? ['1.7.0'] : [version, '1.7.0'])): Record<string, string> => ({
  'package.json': json({ name: 'shop', version, workspaces: ['apps/*'], scripts: { test: 'vitest' } }),
  'apps/web/package.json': json({ name: 'web', version, dependencies: { zod: '^4.0.0' } }),
  'package-lock.json': json({ name: 'shop', version, lockfileVersion: 3, packages: { '': { name: 'shop', version }, 'apps/web': { name: 'web', version }, 'node_modules/zod': { version: '4.0.0' } } }),
  'CHANGELOG.md': log,
});

type Commit = { sha: string; parents: string[] };

/* The files of the base the candidate FIX was checked from, of R, of FIX and of MERGE, which holds merged, or whose files
   GitHub does not name whole where merged is null. Where the base is before R, R changed logic/rules.ts over it. */
const mergeTrees = (R: string, merged: Record<string, string> | null, base = R): Record<string, Record<string, string>> => ({
  [base]: { 'logic/totals.ts': 'totals-0', 'logic/rules.ts': 'rules-0' },
  [R]: { 'logic/totals.ts': 'totals-0', 'logic/rules.ts': base === R ? 'rules-0' : 'rules-1' },
  [FIX]: { 'logic/totals.ts': 'totals-1', 'logic/rules.ts': 'rules-0' },
  ...(merged ? { [MERGE]: merged } : {}),
});
/* A merge of FIX that holds exactly what merging it gives. */
const CLEAN = { 'logic/totals.ts': 'totals-1', 'logic/rules.ts': 'rules-0' };
const mergingFix = (R: string): Commit[] => [{ sha: FIX, parents: [R] }, { sha: MERGE, parents: [R, FIX] }, { sha: VERSIONED, parents: [MERGE] }];

/* Turn N released as v1.7.0, the next turn open, and a patch task whose checked candidate FIX passed every stage on
   release-1.7.1, with the version commit on top of it. line replaces what release-1.7.1 brings over R, its last commit the
   version commit. */
async function patching(options: { line?: Commit[] | ((R: string) => Commit[]); ready?: boolean; versioned?: Record<string, string>; base?: string } = {}) {
  const f = await released({ approval: false });
  await f.round();
  const next = await f.open();
  const { task } = await f.create({ title: 'Patch the totals' });
  const line = typeof options.line === 'function' ? options.line(f.R) : options.line ?? [{ sha: FIX, parents: [f.R] }, { sha: VERSIONED, parents: [FIX] }];
  f.repo.heads[`task-${task.number}`] = FIX;
  f.repo.heads[BRANCH] = VERSIONED;
  f.repo.holds[FIX] = [f.R, BASE];
  f.repo.between[`${f.R}..${FIX}`] = [{ sha: FIX, parents: [f.R] }];
  let under = [f.R, BASE];
  for (const [at, commit] of line.entries()) {
    f.repo.holds[commit.sha] ??= under;
    f.repo.between[`${f.R}..${commit.sha}`] = line.slice(0, at + 1);
    under = [commit.sha, ...under];
  }
  const parent = line.at(-1)!.parents[0]!;
  f.repo.between[`${parent}..${VERSIONED}`] = [line.at(-1)!];
  f.repo.paths = { [`${parent}..${VERSIONED}`]: VERSION_FILES };
  f.repo.files = { [parent]: filesAt('1.7.0'), [VERSIONED]: options.versioned ?? filesAt('1.7.1') };
  await submit(f.ctx, f.author.id, task.id, { summary: 'Fix the totals.', evidence: 'Focused checks.', review: { baseCommit: options.base ?? f.R } });
  await verdict(f.ctx, f.reviewer.id, task.id, { pass: true, comment: 'Checked the candidate.', reviewedCommit: FIX });
  if (options.ready !== false) await report(f.ctx, f.tester.id, task.id, verified((await f.detail(task.id)).echelons));
  const record = (args: Record<string, unknown> = {}) => f.recordRelease({ commit: VERSIONED, branch: BRANCH, ...args });
  const accept = async (integrationCommit = VERSIONED) => {
    const route = (await f.detail(task.id)).echelons;
    return report(f.ctx, f.head.id, task.id, { done: true, summary: 'Accepted the patched result.', acceptance: { candidateId: route.candidateId!, revision: route.revision, integrationCommit } });
  };
  const ship = async () => {
    f.repo.heads.main = VERSIONED;
    f.repo.tags['v1.7.1'] = VERSIONED;
    await f.round();
  };
  const patches = async () => (await f.db.select().from(turnReleases).where(eq(turnReleases.turnId, f.turn.id))).filter(row => row.commit !== f.R);
  const letters = async () => (await f.db.select().from(waitNotices)).filter(n => n.dedupKey.startsWith('release_tag:'));
  const requireApproval = () => f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
  const autonomous = async () => {
    await requireApproval();
    await f.db.update(departments).set({ autonomousRelease: true }).where(eq(departments.id, f.task.departmentId!));
  };
  return { ...f, next, patch: task, record, accept, ship, patches, letters, requireApproval, autonomous };
}

type Refusal = { status: number; message: string };
const refusal = (moving: Promise<unknown>) => moving.then(() => null, (err: Refusal) => err);

describe('a patch X.N.k belongs to Turn N, which its tag leaves released', () => {
  it('writes no letter on the tag of a recorded patch, and counts nothing of the open turn as released', async () => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    await f.ship();
    expect(await f.letters()).toEqual([]);
    expect(await f.open()).toMatchObject({ id: f.next.id, status: 'open', baseVersion: 'v1.7.0' });
  });

  /* The texts of the letters on release tags, each to the head of the department, whom alone they reach while the open turn
     holds no task. */
  const headLetters = async (f: Awaited<ReturnType<typeof patching>>) => (await f.letters()).map(n => ({ to: n.agentId, text: n.message.text }));

  it('writes the letter on a patch tag no record names, as main moved by hand', async () => {
    const f = await patching();
    await f.ship();
    expect(await headLetters(f)).toEqual([{ to: f.head.id, text: expect.stringContaining('no release of it was recorded before main moved') as unknown }]);
    expect(await f.open()).toMatchObject({ id: f.next.id, status: 'open' });
  });

  it('writes the letter on the tag of a patch whose record no longer stands, and accepts nothing through it', async () => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    /* Recorded where the department asked no approval of a commit; it asks one of every commit before main moves. */
    await f.requireApproval();
    await f.ship();
    expect(await headLetters(f)).toEqual([{ to: f.head.id, text: expect.stringContaining('the approval its release record relied on no longer stands') as unknown }]);
    const refused = await refusal(f.accept());
    expect(refused).toMatchObject({ status: 409, message: expect.stringContaining('no longer stands') as unknown });
    expect(await loadTask(f.db, f.patch.id)).toMatchObject({ turnId: null, status: expect.not.stringMatching(/done/) as unknown });
  });

  /* A result accepted into the open turn, held by the commit of the tag. */
  async function openResult(f: Awaited<ReturnType<typeof patching>>) {
    const late = await f.lateResult();
    await f.db.update(tasks).set({ turnId: f.next.id }).where(eq(tasks.id, late.id));
    await f.db.insert(taskEvents).values({ companyId: late.companyId, taskId: late.id, kind: 'report', text: 'Accepted.', data: { done: true, acceptedCandidate: { commit: OPEN_WORK } } });
    f.repo.holds[VERSIONED] = [OPEN_WORK, ...f.repo.holds[VERSIONED]!];
  }

  it.each(['v1.7.1', 'v1.8.0'])('writes the letter on a tag %s on a recorded patch that carries work of the open turn', async tag => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    await openResult(f);
    f.repo.heads.main = VERSIONED;
    f.repo.tags[tag] = VERSIONED;
    await f.round();
    expect(await f.letters()).toHaveLength(2);
    expect(await f.open()).toMatchObject({ id: f.next.id });
  });

  it('writes the letter on a newer turn tag with no record, though it carries no accepted result yet', async () => {
    const f = await patching();
    f.repo.heads.main = VERSIONED;
    f.repo.tags['v1.8.0'] = VERSIONED;
    await f.round();
    /* The open turn has no task yet, so only its head hears. */
    expect((await f.letters()).map(n => n.agentId)).toEqual([f.head.id]);
  });

  it('does not name the tag of a recorded patch as what keeps the open turn open to one refused there', async () => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    /* The patch brought other work than this result, which so goes to the open turn, whose branch lacks it. */
    await f.db.update(turnReleases).set({ tasks: [] }).where(eq(turnReleases.commit, VERSIONED));
    await f.ship();
    const refused = await refusal(f.accept(FIX));
    expect(refused).toMatchObject({ status: 409 });
    expect(refused!.message).toContain(`turn-${f.next.number}`);
    expect(refused!.message).not.toContain('v1.7.1');
  });

  it('names a patch tag no record names as made by hand to one refused there', async () => {
    const f = await patching();
    await f.ship();
    const refused = await refusal(f.accept(FIX));
    expect(refused).toMatchObject({ status: 409 });
    expect(refused!.message).toContain(`v1.7.1 was tagged on ${VERSIONED} with no release recorded`);
  });
});

describe('release_turn records a patch of the last release before main moves', () => {
  it('records it on Turn N with who, the commit, the CI and the work it brings, and its tag opens nothing', async () => {
    const f = await patching();
    const answer = await f.record();
    expect(answer).toMatchObject({ isError: false });
    expect(JSON.parse(answer.text)).toMatchObject({ turn: f.turn.number, patch: 'v1.7.1', commit: VERSIONED, baseCommit: f.R, ci: { state: 'green', checks: 3 }, covered: true, next: expect.stringContaining('v1.7.1') as unknown });
    expect(await f.patches()).toEqual([expect.objectContaining({
      turnId: f.turn.id, commit: VERSIONED, baseCommitSha: f.R, ciState: 'green', requestedByAgentId: f.head.id, taskId: f.release.id, covered: true, uncovered: [],
      tasks: [expect.objectContaining({ taskId: f.patch.id, number: f.patch.number, commit: FIX })],
    })]);
    await f.ship();
    expect(await f.letters()).toEqual([]);
    expect(await f.open()).toMatchObject({ id: f.next.id, status: 'open' });
  });

  it('takes the merge that brought the checked candidate by autonomous release, as 0.45.12 was built, with no person', async () => {
    const f = await patching({ line: mergingFix });
    f.repo.trees = mergeTrees(f.R, CLEAN);
    await f.autonomous();
    expect(await f.record()).toMatchObject({ isError: false });
    expect(await f.patches()).toEqual([expect.objectContaining({ commit: VERSIONED, covered: true, uncovered: [], approvalRequestId: null, autonomousReleaseId: expect.any(String) as unknown })]);
    await f.ship();
    expect(await f.letters()).toEqual([]);
    expect((await f.accept()).task).toMatchObject({ status: 'done', turnId: f.turn.id });
  });

  it.each<[string, Record<string, string> | null]>([
    ['a file of its own', { ...CLEAN, 'logic/evil.ts': 'evil' }],
    ['a change of its own in a file the candidate changed', { ...CLEAN, 'logic/totals.ts': 'totals-2' }],
    ['a file removed that the candidate keeps', { 'logic/totals.ts': 'totals-1' }],
    ['the checked change left out, a file the candidate changed kept as the line had it', { 'logic/totals.ts': 'totals-0', 'logic/rules.ts': 'rules-0' }],
    ['files GitHub did not name whole', null],
  ])('takes a merge of the checked candidate with %s only with a person approving the card that names it', async (_, merged) => {
    const f = await patching({ line: mergingFix });
    f.repo.trees = mergeTrees(f.R, merged);
    await f.autonomous();
    const unseen = await f.record();
    expect(unseen.isError).toBe(true);
    for (const word of ['ask_person', `${MERGE} is a merge made outside every checked candidate.`]) expect(unseen.text).toContain(word);
    expect(await f.patches()).toEqual([]);
    const asked = await f.approve(VERSIONED);
    expect(await f.record()).toMatchObject({ isError: false });
    expect(await f.patches()).toEqual([expect.objectContaining({ covered: false, uncovered: [`${MERGE} is a merge made outside every checked candidate.`], approvalRequestId: asked.id, autonomousReleaseId: null })]);
  });

  it('asks a person for a merge with a change of its own also where the department asks no approval of a commit', async () => {
    const f = await patching({ line: mergingFix });
    f.repo.trees = mergeTrees(f.R, { ...CLEAN, 'logic/evil.ts': 'evil' });
    const unseen = await f.record();
    expect(unseen.isError).toBe(true);
    expect(unseen.text).toContain(`${MERGE} is a merge made outside every checked candidate.`);
    expect(await f.patches()).toEqual([]);
  });

  it.each<[string, Record<string, string>, boolean]>([
    ['keeps the change of the line', { ...CLEAN, 'logic/rules.ts': 'rules-1' }, true],
    ['undoes the change of the line with the older file of the candidate', CLEAN, false],
  ])('of a candidate checked from before the release, covers a merge that %s: %s', async (_, merged, covered) => {
    const f = await patching({ line: mergingFix, base: BASE });
    f.repo.between[`${BASE}..${FIX}`] = [{ sha: FIX, parents: [BASE] }];
    f.repo.trees = mergeTrees(f.R, merged, BASE);
    await f.autonomous();
    const recorded = await f.record();
    expect(recorded.isError).toBe(!covered);
    if (!covered) expect(recorded.text).toContain(`${MERGE} is a merge made outside every checked candidate.`);
    expect(await f.patches()).toHaveLength(covered ? 1 : 0);
  });

  it('takes a merge that brought no checked candidate only with a person approving the card that names it', async () => {
    const f = await patching({ line: [{ sha: FIX, parents: [HEAD] }, { sha: MERGE, parents: [FIX, HEAD] }, { sha: VERSIONED, parents: [MERGE] }] });
    await f.autonomous();
    const unseen = await f.record();
    expect(unseen.isError).toBe(true);
    for (const word of ['ask_person', `${MERGE} is a merge made outside every checked candidate.`]) expect(unseen.text).toContain(word);
    expect(await f.patches()).toEqual([]);
    const asked = await f.approve(VERSIONED);
    expect(await f.record()).toMatchObject({ isError: false });
    expect(await f.patches()).toEqual([expect.objectContaining({ covered: false, uncovered: [`${MERGE} is a merge made outside every checked candidate.`], approvalRequestId: asked.id, autonomousReleaseId: null })]);
    await f.ship();
    expect(await f.letters()).toEqual([]);
  });

  it('refuses a patch before any turn of the department was released', async () => {
    const f = await releasing();
    const answer = await f.recordRelease({ commit: VERSIONED, branch: BRANCH });
    expect(answer).toMatchObject({ isError: true, text: expect.stringContaining('No turn of your department was released yet') as unknown });
  });

  type Patching = Awaited<ReturnType<typeof patching>>;
  it.each<[string, Record<string, unknown>, (f: Patching) => void, string[]]>([
    ['a branch of the release itself', { branch: 'release-1.7.0' }, () => {}, ['release-1.7.0', 'release-1.7.1']],
    ['a branch of another line', { branch: 'release-1.6.1' }, () => {}, ['release-1.6.1', 'v1.7.0']],
    ['a commit its branch does not hold', {}, f => { f.repo.heads[BRANCH] = FIX; }, [BRANCH, 'does not hold', VERSIONED]],
    ['a commit with no package.json to read', {}, f => { delete f.repo.files![VERSIONED]!['package.json']; }, ['package.json', VERSIONED]],
    ['a commit whose package.json names another version', {}, f => { f.repo.files![VERSIONED] = filesAt('1.7.2'); }, ['package.json', '1.7.2', '1.7.1']],
    ['a repository without the tag of the release', {}, f => { delete f.repo.tags['v1.7.0']; }, ['v1.7.0']],
    ['a commit that does not hold the release', {}, f => { f.repo.tags['v1.7.0'] = STRAY; }, ['does not hold', 'v1.7.0']],
    ['a commit main holds already', {}, f => { f.repo.heads.main = VERSIONED; }, ['already holds']],
    ['a commit that does not hold main', {}, f => { f.repo.heads.main = STRAY; f.repo.holds[STRAY] = [f.R, BASE]; }, ['does not hold', 'main']],
    ['work of the open turn', {}, f => { f.repo.heads[`turn-${f.next.number}`] = TURN_HEAD; f.repo.holds[TURN_HEAD] = [FIX, f.R, BASE]; }, ['turn-', FIX]],
    ['red CI', {}, f => { f.repo.ci = { state: 'red', check: 'Images / test', url: null, outcome: 'failure' }; }, ['CI is red', VERSIONED]],
    ['an open turn branch that cannot be read', {}, f => {
      const read = f.ctx.readCommit!;
      f.ctx.readCommit = async (...args) => ('branch' in args[1] && args[1].branch === `turn-${f.next.number}` ? { problem: 'GitHub did not answer.' } : read(...args));
    }, ['the branch of the open turn, could not be read']],
  ])('refuses %s, and records nothing', async (_what, args, change, words) => {
    const f = await patching();
    change(f);
    const answer = await f.record(args);
    expect(answer.isError).toBe(true);
    for (const word of words) expect(answer.text).toContain(word);
    expect(await f.patches()).toEqual([]);
  });

  it.each<[string, Parameters<typeof patching>[0], string]>([
    ['a commit no task brought', { line: [{ sha: FIX, parents: [HEAD] }, { sha: STRAY, parents: [FIX] }, { sha: VERSIONED, parents: [STRAY] }] }, STRAY],
    ['a task that has not passed every stage', { ready: false }, FIX],
    ['a version commit that changes more than versions', { versioned: { ...filesAt('1.7.1'), 'package.json': json({ name: 'shop', version: '1.7.1', workspaces: ['apps/*'], scripts: { test: 'vitest', postinstall: 'node steal.js' } }) } }, VERSIONED],
    ['a version commit that moves a dependency', { versioned: { ...filesAt('1.7.1'), 'package-lock.json': filesAt('1.7.1')['package-lock.json']!.replace('"4.0.0"', '"4.0.1"') } }, VERSIONED],
    ['a version commit that names another version for a workspace', { versioned: { ...filesAt('1.7.1'), 'apps/web/package.json': filesAt('1.7.2')['apps/web/package.json']! } }, VERSIONED],
    ['a version commit that rewrites older release notes', { versioned: filesAt('1.7.1', changelog(['1.7.1', '1.7.0']).replace('Fixed in 1.7.0.', 'Nothing.')) }, VERSIONED],
    ['a version commit that adds notes of another release', { versioned: filesAt('1.7.1', changelog(['1.7.2', '1.7.0'])) }, VERSIONED],
  ])('refuses %s, naming it, with no card that lets it through', async (_what, options, commit) => {
    const f = await patching(options);
    const answer = await f.record();
    expect(answer.isError).toBe(true);
    for (const word of ['passed all their stages', commit]) expect(answer.text).toContain(word);
    await f.approve(VERSIONED);
    expect((await f.record()).isError).toBe(true);
    expect(await f.patches()).toEqual([]);
  });

  it('records it where the open turn has no branch yet', async () => {
    const f = await patching();
    delete f.repo.heads[`turn-${f.next.number}`];
    expect(await f.record()).toMatchObject({ isError: false });
  });

  it('takes no work of a task whose Tests report no longer stands', async () => {
    const f = await patching();
    await f.db.update(taskEvents).set({ data: sql`${taskEvents.data} - 'verifiedCandidate'` }).where(eq(taskEvents.taskId, f.patch.id));
    expect(await f.record()).toMatchObject({ isError: true, text: expect.stringContaining(FIX) as unknown });
    expect(await f.patches()).toEqual([]);
  });

  it.each<[string, (f: Patching) => Promise<unknown>, string]>([
    ['a task it brings changed', f => f.db.update(taskRoutes).set({ revision: sql`${taskRoutes.revision} + 1` }).where(eq(taskRoutes.taskId, f.patch.id)), 'changed meanwhile'],
    ['the open turn was released', f => f.db.update(turns).set({ status: 'closed', version: 'v1.8.0', closedAt: new Date() }).where(eq(turns.id, f.next.id)), 'released meanwhile'],
  ])('records nothing where %s while CI was read', async (_what, change, words) => {
    const f = await patching();
    const read = f.ctx.readCi!;
    f.ctx.readCi = async (...args) => {
      await change(f);
      return read(...args);
    };
    expect(await f.record()).toMatchObject({ isError: true, text: expect.stringContaining(words) as unknown });
    expect(await f.patches()).toEqual([]);
  });

  it('refuses a version commit that changes other files too', async () => {
    const f = await patching();
    f.repo.paths![`${FIX}..${VERSIONED}`] = [...VERSION_FILES, 'apps/server/src/main.ts'];
    const answer = await f.record();
    expect(answer.isError).toBe(true);
    for (const word of ['passed all their stages', `${VERSIONED} came in with no accepted candidate.`]) expect(answer.text).toContain(word);
    expect(await f.patches()).toEqual([]);
  });

  it('asks the approval of exactly the commit where the department requires it', async () => {
    const f = await patching();
    await f.db.insert(approvalPolicies).values({ companyId: f.task.companyId, departmentId: f.task.departmentId!, channel: 'commit', mode: 'every' });
    expect(await f.record()).toMatchObject({ isError: true, text: expect.stringContaining(`approval of exactly ${VERSIONED}`) as unknown });
    const asked = await f.approve(VERSIONED);
    expect(await f.record()).toMatchObject({ isError: false });
    expect(await f.patches()).toEqual([expect.objectContaining({ approvalRequestId: asked.id })]);
  });

  it('starts CI on the release branch where none ran, and records it once CI is green', async () => {
    const f = await patching();
    f.repo.ci = { state: 'absent' };
    const answer = await f.record();
    expect(answer.isError).toBe(false);
    expect(JSON.parse(answer.text)).toMatchObject({ recorded: false, ci: { state: 'started' } });
    expect(f.repo.dispatched).toEqual([{ branch: BRANCH, commit: VERSIONED }]);
    await f.round();
    expect(await f.patches()).toEqual([]);
    f.repo.ci = { state: 'green', checks: 5 };
    await f.round();
    expect(await f.patches()).toEqual([expect.objectContaining({ commit: VERSIONED, ciChecks: 5, requestedByAgentId: f.head.id })]);
    expect(f.errors).toEqual([]);
  });
});

describe('a task whose checked candidate came to main through a patch is accepted with report', () => {
  it.each([['the commit of the patch', VERSIONED], ["the candidate's own commit", FIX]])('takes %s as the integration commit, and the task joins Turn N', async (_what, integration) => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    await f.ship();
    expect((await f.accept(integration)).task).toMatchObject({ status: 'done', turnId: f.turn.id });
    expect(await f.open()).toMatchObject({ id: f.next.id });
  });

  it('refuses it before main moved to the patch', async () => {
    const f = await patching();
    expect((await f.record()).isError).toBe(false);
    expect(await refusal(f.accept())).toMatchObject({ status: 409 });
    expect(await loadTask(f.db, f.patch.id)).toMatchObject({ turnId: null });
  });

  it.each<[string, boolean, string]>([
    ['a patch with no record', false, VERSIONED],
    ['a commit of the patch that does not hold the candidate', true, HEAD],
  ])('refuses %s', async (_what, recorded, integration) => {
    const f = await patching();
    if (recorded) expect((await f.record()).isError).toBe(false);
    await f.ship();
    expect(await refusal(f.accept(integration))).toMatchObject({ status: 409 });
    expect(await loadTask(f.db, f.patch.id)).toMatchObject({ turnId: null, status: expect.not.stringMatching(/done/) as unknown });
  });
});
