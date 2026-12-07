import { createHash } from 'node:crypto';
import { and, asc, desc, eq, inArray, isNotNull, isNull, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, autonomousReleases, companies, departments, taskEvents, tasks, turnReleases, turns, type ReleasedTask } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { ApiError } from '../../errors.js';
import { repoAt } from '../departments/repository.js';
import { commitApprovalNaming, commitApprovalRequired, exactCommitApproval } from './commit-approval.js';
import { refuse, type Task, type Tx } from './state.js';
import { heldLineage } from '../testruns/compare.js';
import { githubName, GitHubRateLimited, resetTime, withRepoCompany, type RateLimit } from '../testruns/github-limit.js';
import { ensureOpenTurn, openTurnOf } from './turn-department.js';
import { newerVersion, patchOf, versionsNewestFirst } from './turn-tags.js';

/* Where an accepted result goes, and how it joins a release. The open turn of a top-level department gathers the results
   accepted into its branch turn-<number>; its release takes that branch to main. A product, or a part of a department, that
   keeps a repository of its own has no turn: its results go to its main line straight, with a person approving each. */

export type BranchProofReader = Partial<Pick<Ctx, 'readGitAncestry' | 'readCompare' | 'readMerged'>>;
type Reader = BranchProofReader & Pick<Ctx, 'db' | 'bus'> & Partial<Pick<Ctx, 'config' | 'readCommit' | 'readBranches' | 'createBranch' | 'readTags'>>;
type Turn = typeof turns.$inferSelect;
type Release = typeof turnReleases.$inferSelect;
type Repo = NonNullable<Awaited<ReturnType<typeof repoAt>>>['repo'];
/* The repository as CI is read and started on it too: with the release workflow its settings name. */
export type IntegrationTarget = { repo: Repo & { releaseWorkflow: string | null }; branch: string; turn: Turn | null };

const lockCompany = (tx: Tx, companyId: string) => tx.select(idOnly(companies)).from(companies).where(eq(companies.id, companyId)).for('no key update');

/* The repository the result is in and the branch it goes to: its department's open turn, opened if it has none, or its own
   main line. None where it keeps no repository. */
export async function integrationTarget(ctx: Reader, task: Pick<Task, 'companyId' | 'productId' | 'departmentId'>): Promise<IntegrationTarget | null> {
  if (!ctx.config) return null;
  const found = await repoAt({ db: ctx.db, config: ctx.config }, [task.productId, task.departmentId]);
  if (!found) return null;
  const repo = withRepoCompany({ ...found.repo, releaseWorkflow: found.department.repoReleaseWorkflow }, task.companyId);
  if (found.department.parentId) return { repo, branch: repo.branch, turn: null };
  const turn = await openTurnOf(ctx.db, task.companyId, found.department.id)
    ?? await ctx.db.transaction(async tx => { await lockCompany(tx, task.companyId); return ensureOpenTurn(tx, task.companyId, found.department.id); });
  /* Its repository went away meanwhile. */
  if (!turn) return null;
  return { repo, branch: `turn-${turn.number}`, turn };
}

export class BranchProofUnavailable extends ApiError {
  constructor(message: string, limit?: RateLimit) {
    super(409, 'conflict', message, limit ? 'github_rate_limited' : 'commit_history_unavailable', limit ? { resetTime: resetTime(limit) } : undefined);
  }
}

const SHA = /^[0-9a-f]{40}$/;
const proofCache = new WeakMap<BranchProofReader, Map<string, boolean>>();
const MAX_PROOFS = 4096;
const PROOF_TIMEOUT_MS = 10_000;

function rememberProof(proved: Map<string, boolean>, key: string, holds: boolean): void {
  if (!proved.has(key) && proved.size >= MAX_PROOFS) proved.delete(proved.keys().next().value!);
  proved.set(key, holds);
}

const proofKey = (repo: Repo, head: string, commit: string): string | null =>
  SHA.test(head) && SHA.test(commit) ? createHash('sha256').update(JSON.stringify([repo.url, repo.token, head, commit])).digest('hex') : null;

function proofStore(ctx: BranchProofReader): Map<string, boolean> {
  let proved = proofCache.get(ctx);
  if (!proved) {
    proved = new Map<string, boolean>();
    proofCache.set(ctx, proved);
  }
  return proved;
}

async function readHolds(ctx: BranchProofReader, repo: Repo, head: string, commit: string): Promise<boolean> {
  const git = await ctx.readGitAncestry?.(repo, head, commit, PROOF_TIMEOUT_MS).catch(() => null);
  return git ?? restHolds(ctx, repo, head, commit);
}

/* Both 40-hex SHAs are immutable, so positive and negative ancestry proofs hold forever for the same repository and credential. */
export async function branchHolds(ctx: BranchProofReader, repo: Repo, head: string, commit: string): Promise<boolean> {
  if (head === commit) return true;
  const key = proofKey(repo, head, commit);
  if (!key) return restHolds(ctx, repo, head, commit);
  const proved = proofStore(ctx);
  const cached = proved.get(key);
  if (cached !== undefined) return cached;
  const holds = await readHolds(ctx, repo, head, commit);
  rememberProof(proved, key, holds);
  return holds;
}

type CompareResult = Awaited<ReturnType<NonNullable<BranchProofReader['readCompare']>>>;

function compareHolds(compared: CompareResult | undefined, commit: string, head: string): boolean | null {
  if (!compared) return null;
  if (heldLineage(compared, commit, head)) return true;
  if (compared.complete) return null;
  if (compared.rateLimit) throw new GitHubRateLimited(compared.rateLimit);
  return compared.reason === 'not-an-ancestor' ? false : null;
}

const historyUnavailable = (repo: Repo): BranchProofUnavailable => new BranchProofUnavailable(
  githubName(repo.url) ? "GitHub didn't answer with the commit history. Try again." : 'The repository could not confirm the commit history. Try again.',
);

async function restHolds(ctx: BranchProofReader, repo: Repo, head: string, commit: string): Promise<boolean> {
  try {
    const merged = await ctx.readMerged?.(repo, { base: head, head: commit }, PROOF_TIMEOUT_MS);
    if (merged !== undefined && merged !== null) return merged;
    const compared = compareHolds(await ctx.readCompare?.(repo, { base: commit, head }, PROOF_TIMEOUT_MS), commit, head);
    if (compared !== null) return compared;
  } catch (error) {
    if (error instanceof GitHubRateLimited) throw new BranchProofUnavailable(error.message, error.limit);
  }
  throw historyUnavailable(repo);
}

/* The head of a branch as the repository says it now, or why it could not say. A tag of its name is no branch: it stands for
   no line, as a ref written in place of a deleted branch would otherwise. */
export async function headOf(ctx: Reader, repo: Repo, branch: string): Promise<string | null> {
  if (!ctx.readCommit) return null;
  try {
    const at = await ctx.readCommit(repo, { branch }, 5_000);
    return 'problem' in at || at.branch !== branch || at.tag ? null : at.commitSha;
  } catch {
    return null;
  }
}

type Maker = Pick<Ctx, 'db'> & Partial<Pick<Ctx, 'readBranches' | 'createBranch'>>;
type Heads = Awaited<ReturnType<NonNullable<Ctx['readBranches']>>>;
type TurnBranch = { head: string; made: boolean } | { problem: string };

/* Where a turn's branch is made from: the commit the turn starts from, else the release it came from, else main's head. */
const startOf = (turn: Turn, heads: Record<string, string>, main: string): string | undefined => turn.startCommit ?? turn.baseCommit ?? heads[main];

/* The branch another made while this one was being made, read again after the push was refused. */
function madeMeanwhile(after: Heads, branch: string): TurnBranch | null {
  const head = 'problem' in after ? undefined : after.heads[branch];
  return head ? { head, made: false } : null;
}

/* A turn that started nowhere starts from the commit its branch was made from. */
async function keepStart(db: Maker['db'], turn: Turn, from: string): Promise<void> {
  if (turn.startCommit) return;
  await db.update(turns).set({ startCommit: from }).where(and(eq(turns.id, turn.id), eq(turns.status, 'open'), isNull(turns.startCommit)));
}

/* The branch of an open turn, made where the repository has none yet, from where the turn starts. It is only ever made, never
   moved: one that is there, or one another made meanwhile, stays as it is. */
export async function ensureTurnBranch(ctx: Maker, repo: Repo, turn: Turn): Promise<TurnBranch> {
  const branch = `turn-${turn.number}`;
  const { readBranches, createBranch } = ctx;
  if (!readBranches || !createBranch) return { problem: `${branch} could not be read. Try again.` };
  const heads = () => readBranches(repo, 5_000).catch((): Heads => ({ problem: `Hornhoof could not read the branches of ${repo.url}.` }));
  const before = await heads();
  if ('problem' in before) return { problem: `${branch} could not be read: ${before.problem}` };
  const there = before.heads[branch];
  if (there) return { head: there, made: false };
  const from = startOf(turn, before.heads, repo.branch);
  if (!from) return { problem: `${branch} is not in ${repo.url}, and neither is ${repo.branch} to make it from.` };
  const made = await createBranch(repo, branch, from, 10_000).catch(() => ({ problem: `Hornhoof could not create the branch ${branch} in ${repo.url}.` }));
  if ('problem' in made) return madeMeanwhile(await heads(), branch) ?? { problem: `${branch} is not in the repository yet, and ${made.problem}` };
  await keepStart(ctx.db, turn, from);
  return { head: from, made: true };
}

/* The head of the turn branch, made first where the repository has none yet, as after a migration or a repository just
   connected. */
async function turnHead(ctx: Reader, target: IntegrationTarget & { turn: Turn }): Promise<string> {
  const head = await headOf(ctx, target.repo, target.branch);
  if (head) return head;
  const branch = await ensureTurnBranch(ctx, target.repo, target.turn);
  if ('problem' in branch) throw refuse(409, 'task_changed', branch.problem);
  return branch.head;
}

/* The record of a release that a version tag on commit stands on: one made for that exact commit before main moved to it,
   from a main line the commit holds. None for a tag made by hand. */
export async function recordOfTag(ctx: Reader, repo: Repo, records: Release[], commit: string): Promise<Release | null> {
  const record = records.find(r => r.commit === commit && r.baseCommitSha !== commit);
  return record && (await branchHolds(ctx, repo, commit, record.baseCommitSha)) ? record : null;
}

/* The version tags of the repository newer than where the turn started, the newest first; none when they cannot be read. */
async function tagsSince(ctx: Reader, repo: Repo, baseVersion: string): Promise<[string, string][]> {
  const read = await ctx.readTags?.(repo, 10_000).catch(() => null);
  if (!read || 'problem' in read) return [];
  return versionsNewestFirst(read.tags).filter(([version]) => newerVersion(version, baseVersion));
}

/* The last turn of the department that a version tag released, the one its patches are of. */
export async function lastReleasedTurn(db: Db | Tx, companyId: string, departmentId: string): Promise<Turn | null> {
  const [turn] = await db.select().from(turns).where(and(eq(turns.companyId, companyId), eq(turns.departmentId, departmentId), eq(turns.status, 'closed'), isNotNull(turns.version)))
    .orderBy(desc(turns.closedAt), desc(turns.number)).limit(1);
  return turn ?? null;
}

/* The commits of the results accepted into a turn, as their reports keep them. */
async function resultCommits(db: Db, turn: Turn): Promise<string[]> {
  const rows = await db.select({ commit: sql<string | null>`coalesce(${taskEvents.data}->'acceptedCandidate'->>'commit', ${taskEvents.data}->'integration'->>'commit')` })
    .from(taskEvents).innerJoin(tasks, eq(tasks.id, taskEvents.taskId)).where(and(eq(tasks.turnId, turn.id), eq(taskEvents.kind, 'report')));
  return [...new Set(rows.flatMap(row => (row.commit && SHA.test(row.commit) ? [row.commit] : [])))];
}

export type Patched = { turn: Turn; release: Release };

/* The patch of the department's last release a tag newer than where the open turn started is, with the turn it is of: vX.N.k
   on a commit that holds that release, that a record of that turn names (patch-releases.ts), and that brings no result of the
   open turn, which only that turn's release takes. None for any other tag, as one made by hand on commits no record names. */
export async function patchOfTag(ctx: Reader, repo: Repo, open: Turn, version: string, commit: string): Promise<Patched | null> {
  const released = await lastReleasedTurn(ctx.db, open.companyId, open.departmentId!);
  if (!released?.commit || !patchOf(released.version!, version) || !(await branchHolds(ctx, repo, commit, released.commit))) return null;
  const records = await ctx.db.select().from(turnReleases).where(eq(turnReleases.turnId, released.id)).orderBy(desc(turnReleases.createdAt));
  const release = await recordOfTag(ctx, repo, records, commit);
  if (!release) return null;
  for (const result of await resultCommits(ctx.db, open)) {
    if (await branchHolds(ctx, repo, commit, result) && !(await branchHolds(ctx, repo, released.commit, result))) return null;
  }
  return { turn: released, release };
}

/* Who passed the results of a release: checkers by their verdicts on the exact commits, and holders of turnkey work by the
   reports they closed it with after their own checks, at stage turnkey. Each still at work, or null. */
export async function liveCheckers(db: Ctx['db'] | Tx, released: ReleasedTask[]): Promise<{ id: string; name: string; stage: string }[] | null> {
  const events = (ids: string[], kind: 'verdict' | 'report') => ids.map(Number).filter(Number.isSafeInteger).map(id => [id, kind] as const);
  const kinds = new Map([...events(released.flatMap(r => r.verdicts), 'verdict'), ...events(released.flatMap(r => r.report ? [r.report] : []), 'report')]);
  if (!kinds.size) return null;
  const rows = await db.select({ id: taskEvents.id, kind: taskEvents.kind, agentId: agents.id, name: agents.name, removedAt: agents.removedAt, switchedOffAt: agents.switchedOffAt, stage: sql<string>`coalesce(${taskEvents.data}->>'stage', 'review')` })
    .from(taskEvents).innerJoin(agents, eq(agents.id, taskEvents.agentId)).where(inArray(taskEvents.id, [...kinds.keys()])).orderBy(asc(taskEvents.id));
  if (rows.length !== kinds.size || rows.some(row => kinds.get(row.id) !== row.kind || row.removedAt || row.switchedOffAt)) return null;
  return rows.map(row => ({ id: row.agentId, name: row.name, stage: row.kind === 'report' ? 'turnkey' : row.stage }));
}

/* The approval a record relied on still stands: of its commit, and where it brought what no check covers, of the card Hornhoof
   named exactly that on. */
const approvalStands = (tx: Tx, turn: Turn, record: Release, taskId: string, requestId: string): Promise<string | null> => record.covered
  ? exactCommitApproval(tx, turn.companyId, taskId, record.commit, requestId)
  : commitApprovalNaming(tx, turn.companyId, taskId, record.commit, record.uncovered, requestId);

/* The autonomous release a record relied on still stands: the department keeps it on, its entry names the commit and each
   checker of what it brings is at work. */
async function autonomyStands(tx: Tx, turn: Turn, record: Release, entryId: string): Promise<boolean> {
  const [department] = await tx.select({ on: departments.autonomousRelease }).from(departments).where(eq(departments.id, turn.departmentId!)).for('share');
  const [entry] = await tx.select(idOnly(autonomousReleases)).from(autonomousReleases).where(and(eq(autonomousReleases.id, entryId), eq(autonomousReleases.commitSha, record.commit)));
  return !!department?.on && !!entry && (await liveCheckers(tx, record.tasks)) !== null;
}

/* The approval the record relied on still stands. A record never stands or falls by a run of Hornhoof's machines or by the
   repository's CI read again: what the host said of the commit was read as the release was recorded. A record that kept
   neither a CI result nor a run is none. A release recorded without approval still follows the department's commit rule. */
export async function recordStands(tx: Tx, turn: Turn, record: Release): Promise<boolean> {
  if (!record.runId && !record.ciState) return false;
  if (record.approvalRequestId) return Boolean(record.taskId && await approvalStands(tx, turn, record, record.taskId, record.approvalRequestId));
  if (!record.autonomousReleaseId) return !(await commitApprovalRequired(tx, turn.companyId, turn.departmentId, true));
  if (!record.covered) return false;
  return autonomyStands(tx, turn, record, record.autonomousReleaseId);
}


/* Whether main holds the patch, which brought the candidate through the commit integration. */
async function broughtThrough(ctx: Reader, repo: Repo, release: Release, main: string, candidate: string, integration: string): Promise<boolean> {
  return await branchHolds(ctx, repo, main, release.commit) && await branchHolds(ctx, repo, release.commit, integration) && await branchHolds(ctx, repo, integration, candidate);
}

/* The recorded patch of the department that brought a task's checked candidate to main through the commit integration, with
   the released turn it is on; none where no such patch has reached main. A record of a released turn that lists the candidate
   of a task still to be accepted is a patch's: the release of the turn itself lists results accepted already. */
export async function patchBringing(ctx: Reader, repo: Repo, departmentId: string, task: Pick<Task, 'id' | 'companyId'>, candidate: string, integration: string): Promise<Patched | null> {
  const records = await ctx.db.select({ turn: turns, release: turnReleases }).from(turnReleases).innerJoin(turns, eq(turns.id, turnReleases.turnId))
    .where(and(eq(turnReleases.companyId, task.companyId), eq(turns.departmentId, departmentId), eq(turns.status, 'closed'),
      sql`${turnReleases.tasks} @> ${JSON.stringify([{ taskId: task.id, commit: candidate }])}::jsonb`))
    .orderBy(desc(turnReleases.createdAt));
  const main = records.length ? await headOf(ctx, repo, repo.branch) : null;
  if (!main) return null;
  for (const record of records) if (await broughtThrough(ctx, repo, record.release, main, candidate, integration)) return record;
  return null;
}

/* The newest version tag of the turn's line, newer than where the turn started, when no release recorded before main moved
   stands behind it and no record names it a patch of the last release: main was tagged by hand, so the tag released nothing and the turn
   stays open. None when the newest such tag is a recorded release, whose turn closes on the next minute, or when the tags
   cannot be read. */
async function tagByHand(ctx: Reader, repo: Repo, turn: Turn): Promise<{ version: string; commit: string } | null> {
  const tags = turn.baseVersion ? await tagsSince(ctx, repo, turn.baseVersion) : [];
  const onLine = async (commit: string) => !turn.baseCommit || branchHolds(ctx, repo, commit, turn.baseCommit);
  for (const [version, commit] of tags) {
    if (!(await onLine(commit))) continue;
    const records = await ctx.db.select().from(turnReleases).where(eq(turnReleases.turnId, turn.id)).orderBy(desc(turnReleases.createdAt));
    if (await recordOfTag(ctx, repo, records, commit)) return null;
    if (!(await patchOfTag(ctx, repo, turn, version, commit))) return { version, commit };
  }
  return null;
}

/* What the one who joins a result to the turn branch does next: given the head of the turn branch and whether the result
   holds it, a fast-forward of the turn branch, or first the turn branch taken into the result. */
type JoinStep = (head: string, holdsHead: boolean) => string;

/* Why the turn branch does not hold the result, and the step that joins it, as the repository stands. A turn left open by a
   tag made by hand says so first, with the step its head takes to release it. */
async function notInTurn(ctx: Reader, target: IntegrationTarget & { turn: Turn }, head: string, commit: string, step: JoinStep) {
  const next = step(head, await branchHolds(ctx, target.repo, commit, head));
  const tag = await tagByHand(ctx, target.repo, target.turn);
  if (!tag) return refuse(409, 'task_changed', `${target.branch} does not hold ${commit}: ${next}`);
  const { branch, repo, turn } = target;
  return refuse(409, 'task_changed', `${branch} does not hold ${commit}. Turn ${turn.number} is still open: ${tag.version} was tagged on ${tag.commit} with no release recorded with release_turn before ${repo.branch} moved, so it released nothing of Turn ${turn.number}, and its results still join ${branch}. The head of the department releases it: take ${repo.branch} into ${branch}, have the repository's CI go green on that release, record it with release_turn, then fast-forward ${repo.branch} to it and tag it. For this result: ${next}`);
}

/* The turn branch holds the result's commit, and the commit the turn started from, the head of the turn before it as that
   one was released: else what that turn left out would be lost from every release. */
export async function requireInTurn(ctx: Reader, target: IntegrationTarget & { turn: Turn }, commit: string, step: JoinStep): Promise<string> {
  const head = await turnHead(ctx, target);
  if (!(await branchHolds(ctx, target.repo, head, commit))) throw await notInTurn(ctx, target, head, commit, step);
  const start = target.turn.startCommit;
  if (start && !(await branchHolds(ctx, target.repo, head, start))) {
    throw refuse(409, 'task_invalid', `${target.branch} does not hold ${start}, the head of the turn before it as that one was released. Create ${target.branch} from ${start}, or take ${start} into it, then fast-forward it again.`);
  }
  return head;
}

/* In the transaction that gives the task its turn, with the company held first: the turn it was read into is still its
   department's open one. A release closed it meanwhile, so the result goes into the next one. */
export async function requireSameTurn(tx: Tx, task: Pick<Task, 'number' | 'companyId'>, turn: Turn, commit: string): Promise<void> {
  const [open] = await tx.select().from(turns).where(and(eq(turns.companyId, task.companyId), eq(turns.departmentId, turn.departmentId!), eq(turns.status, 'open')));
  if (open?.id === turn.id) return;
  const next = open ? `turn-${open.number}` : 'the next turn branch';
  throw refuse(409, 'task_changed', `Turn ${turn.number} was released while #${task.number} joined it, so the result goes into the next release: fast-forward ${next} to ${commit} and close #${task.number} again. If ${next} already holds ${commit}, it is the same commit and needs no new check; only a merge into the candidate makes a new candidate to check again.`);
}
