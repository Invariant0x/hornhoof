import type { EchelonCandidate } from '@hornhoof/protocol/echelons';
import { and, asc, eq, inArray, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { taskRoutes, tasks, turnReleases, turns, type ReleasedTask } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { repoDepartmentIds } from './autonomous-release.js';
import { requiredStagesComplete } from './echelons-accept.js';
import { currentCandidate } from './echelons-candidates.js';
import { requireTestsReport } from './echelons-tests.js';
import { note } from './events.js';
import { requireCi, type CiResult } from './release-ci.js';
import { startCi } from './release-dispatch.js';
import {
  checkedBy, ciColumns, ciView, commitsBetween, coverage, holderTask, lockCompany, logAutonomous, mainBefore, needsPerson, openRelease, recordedByRound,
  releaseApproval, releaseTarget, startedView, uncheckedInRelease, type Accepted, type Reader, type Release, type ReleaseAt, type ReleaseInput,
} from './releases.js';
import type { Route } from './route-records.js';
import { refuse, type Task, type Tx } from './state.js';
import { openTurnOf } from './turn-department.js';
import { branchHolds, BranchProofUnavailable, headOf, lastReleasedTurn, type IntegrationTarget } from './turn-integration.js';
import { patchOf } from './turn-tags.js';
import { uncheckedLines, type UncheckedItem } from './unchecked.js';
import { isVersionCommit } from './version-commit.js';

/* A patch X.N.k of the department's last release, Turn N tagged vX.N.0. Its holder records it before main moves, on branch
   release-X.N.k, as a turn's release is recorded: the same CI, approval and record, kept on Turn N. It brings work of the
   department's tasks that passed all their stages, the merges that brought it and the version commit, and nothing else:
   nothing from the open turn's branch, and no approval lets in a commit no check covers. A merge that brought anything but
   the checked change of a candidate goes in only with a person's approval of a card naming it, as for a turn. Its tag closes nothing and the open
   turn stays open (turn-integration.ts); each task it brought is closed with report on a commit of it, and joins Turn N. */

type Turn = typeof turns.$inferSelect;
type Repo = IntegrationTarget['repo'];
/* The readers of a patch: those of a release, and the files of a commit, which prove what a merge brought. */
type PatchReader = Reader & Partial<Pick<Ctx, 'readTree'>>;
type Compared = { sha: string; parents: string[] };
type Asker = Pick<Task, 'companyId' | 'productId' | 'departmentId'>;
export type PatchInput = ReleaseInput & { branch: string };
/* Where a patch goes: its release branch as the repository has it, the open turn it leaves open, the released turn it is of,
   its version and main under it. */
type Place = { repo: Repo; branch: string; head: string; open: Turn; released: Turn; version: string; base: string };
/* A task whose current candidate passed every stage, with the revision it passed them at. */
type Ready = Accepted & { candidate: EchelonCandidate; revision: number };

const BRANCH = /^release-(\d+\.\d+\.\d+)$/;

/* The version a patch branch names, which must be a patch of the last release. */
function patchVersion(released: Turn, branch: string): string {
  const version = BRANCH.exec(branch)?.[1];
  if (version && patchOf(released.version!, `v${version}`)) return version;
  const line = /^v(\d+\.\d+)\.0$/.exec(released.version!)?.[1];
  const where = line ? `its patches go on branches release-${line}.1, release-${line}.2 and so on` : 'only a release X.N.0 takes patches';
  throw refuse(409, 'task_invalid', `${branch} is no branch of a patch of Turn ${released.number}, released as ${released.version}: ${where}.`);
}

/* The head of the release branch, which holds the commit. */
async function requireOnBranch(ctx: Reader, repo: Repo, branch: string, commit: string): Promise<string> {
  const head = await headOf(ctx, repo, branch);
  if (head && await branchHolds(ctx, repo, head, commit)) return head;
  throw refuse(409, 'task_changed', `${branch} does not hold ${commit}${head ? `: it is at ${head}` : ', or it could not be read'}. A patch is a commit of its release branch.`);
}

function versionNamed(text: string): unknown {
  try { return (JSON.parse(text) as { version?: unknown }).version; } catch { return undefined; }
}

/* The commit names the version of its branch in its package.json. */
async function requireVersion(ctx: Reader, repo: Repo, commit: string, version: string): Promise<void> {
  const read = await ctx.readRepoFile?.(repo, 'package.json', commit, 10_000);
  if (!read || 'problem' in read) throw refuse(409, 'repo_invalid', `package.json of ${commit}, where a patch names its version, could not be read${read ? `: ${read.problem}` : '.'} Nothing was recorded.`);
  const named = versionNamed(read.text);
  if (named !== version) throw refuse(409, 'task_invalid', `package.json of ${commit} names version ${typeof named === 'string' ? named : 'none'}, not ${version} as its branch release-${version} does. Move the version with the version commit.`);
}

/* The commit goes on from the release it patches. */
async function requireOnRelease(ctx: Reader, repo: Repo, released: Turn, commit: string): Promise<void> {
  const tag = released.version!;
  const read = await ctx.readTags?.(repo, 30_000);
  if (!read || 'problem' in read) throw refuse(409, 'repo_invalid', `The tags of the repository could not be read, so ${tag} is not proved. Try again.`);
  const at = read.tags[tag];
  if (!at) throw refuse(409, 'task_invalid', `The repository has no tag ${tag}, the release a patch goes on from.`);
  if (!(await branchHolds(ctx, repo, commit, at))) throw refuse(409, 'task_invalid', `${commit} does not hold ${tag} at ${at}: a patch goes on from its release.`);
}

/* Where the patch goes: after the department's last release, on its own branch, whose commit names that version, holds the
   release and goes over main. A refusal otherwise. */
async function patchPlace(ctx: Reader, companyId: string, target: { repo: Repo; turn: Turn }, { commit, branch }: Pick<PatchInput, 'commit' | 'branch'>): Promise<Place> {
  const released = await lastReleasedTurn(ctx.db, companyId, target.turn.departmentId!);
  if (!released) throw refuse(409, 'task_invalid', `No turn of your department was released yet, so there is nothing to patch: record the release of Turn ${target.turn.number} without branch.`);
  const version = patchVersion(released, branch);
  const { repo } = target;
  const head = await requireOnBranch(ctx, repo, branch, commit);
  await requireVersion(ctx, repo, commit, version);
  await requireOnRelease(ctx, repo, released, commit);
  return { repo, branch, head, open: target.turn, released, version, base: await mainBefore(ctx, repo, commit, branch) };
}

/* The patch brings nothing of the open turn's branch over main. Where that branch holds any commit the patch brings, it holds
   one the patch brings on nothing else of it, so only those are asked. */
async function requireNoOpenWork(ctx: Reader, { repo, open }: Place, commit: string, brought: Compared[]): Promise<void> {
  const branch = `turn-${open.number}`;
  const at = await ctx.readCommit?.(repo, { branch }, 5_000);
  if (at && 'problem' in at && at.missing) return;
  if (!at || 'problem' in at) throw refuse(409, 'repo_invalid', `${branch}, the branch of the open turn, could not be read. Try again.`);
  const inside = new Set(brought.map(c => c.sha));
  for (const first of brought.filter(c => !c.parents.some(parent => inside.has(parent)))) {
    if (await branchHolds(ctx, repo, at.commitSha, first.sha)) throw refuse(409, 'task_invalid', `${commit} brings ${first.sha}, which ${branch} holds: the work of the open turn goes out only with the release of Turn ${open.number}. Build the patch without it.`);
  }
}

/* The task's current candidate where its report of the Tests stage stands behind it, or none. */
async function testedCandidate(db: Ctx['db'], task: Task, route: Route): Promise<EchelonCandidate | null> {
  try {
    const candidate = await currentCandidate(db, task, route);
    await requireTestsReport(db, task, route, candidate);
    return candidate;
  } catch (error) {
    if (error instanceof ApiError && error.status === 409) return null;
    throw error;
  }
}

async function readyResult(db: Ctx['db'], task: Task, route: Route, brought: Set<string>): Promise<Ready | null> {
  if (route.state.resultKind !== 'code' || !requiredStagesComplete(route)) return null;
  const candidate = await testedCandidate(db, task, route);
  if (!candidate || !brought.has(candidate.commit)) return null;
  return { task, commit: candidate.commit, candidate, revision: route.revision, ...await checkedBy(db, task, route, candidate), turnkey: null };
}

/* The tasks of the department that passed all their stages, whose candidate the patch brings. */
async function readyResults(ctx: Reader, { open }: Place, brought: Set<string>): Promise<Ready[]> {
  const ids = await repoDepartmentIds(ctx.db, open.companyId, open.departmentId!);
  const rows = await ctx.db.select({ task: tasks, route: taskRoutes }).from(tasks).innerJoin(taskRoutes, eq(taskRoutes.taskId, tasks.id))
    .where(and(eq(tasks.companyId, open.companyId), inArray(tasks.departmentId, ids), sql`${taskRoutes.state}->>'phase' = 'ready'`)).orderBy(asc(tasks.number));
  const results: Ready[] = [];
  for (const { task, route } of rows) {
    const result = await readyResult(ctx.db, task, route, brought);
    if (result) results.push(result);
  }
  return results;
}

/* What no check covers of the patch: gaps no approval lets in, and merges that brought more than checked candidates, which
   only a person's approval of a card naming them lets in, as for a turn. A merge that brought only the checked change of
   candidates, as a release branch takes one with "Merge #N", and the version commit are covered. */
type Gaps = { gaps: UncheckedItem[]; merges: UncheckedItem[] };
/* Each file of a commit by its kind, mode and content. */
type Files = Map<string, string>;

/* The files of commits as GitHub names them, each read once; none where it did not name every file whole. */
function filesOf(ctx: PatchReader, repo: Repo): (commit: string) => Promise<Files | null> {
  const read = new Map<string, Promise<Files | null>>();
  const one = async (commit: string): Promise<Files | null> => {
    const tree = await ctx.readTree?.(repo, commit, 10_000);
    return tree?.complete && tree.entries ? new Map(tree.entries.map(entry => [entry.path, `${entry.type} ${entry.mode} ${entry.sha}`])) : null;
  };
  return commit => {
    if (!read.has(commit)) read.set(commit, one(commit));
    return read.get(commit)!;
  };
}

/* The checked candidates a merge brings after its first parent, or none where any parent after the first is not one. */
function mergedCandidates(merge: Compared, candidates: Map<string, EchelonCandidate>): EchelonCandidate[] | null {
  const checked = merge.parents.slice(1).map(parent => candidates.get(parent));
  return checked.length > 0 && checked.every((candidate): candidate is EchelonCandidate => candidate !== undefined) ? checked : null;
}

/* The files a candidate's checks covered the change of: those of its base and of its commit. */
type Change = { base: Files; head: Files };

async function changeOf(files: (commit: string) => Promise<Files | null>, candidate: EchelonCandidate): Promise<Change | null> {
  const [base, head] = await Promise.all([files(candidate.baseCommit), files(candidate.commit)]);
  return base && head ? { base, head } : null;
}

/* A file the merge holds as its first parent does, or as a candidate's checked change made it from the file as its base held it. */
const keptOrChecked = (path: string, own: Files, line: Files, changes: Change[]): boolean =>
  own.get(path) === line.get(path) || changes.some(({ base, head }) => line.get(path) === base.get(path) && own.get(path) === head.get(path));

/* Whether the merge holds the whole checked change of a candidate: every file it changed over its base, added, changed or
   removed, the merge holds as the candidate does. Part of a checked change is a state no check saw. */
const holdsWhole = (own: Files, { base, head }: Change): boolean =>
  [...new Set([...base.keys(), ...head.keys()])].every(path => base.get(path) === head.get(path) || own.get(path) === head.get(path));

/* Whether a merge brought only the checked change of candidates: each of its parents after the first is one, and every file
   it holds otherwise than its first parent does, added, changed or removed, its first parent holds as that candidate's base
   does and the merge as the candidate does. Nothing of the merge's own goes in so, as a conflict resolved by hand or a
   change written into it, and no change of the line is undone with an older file of a candidate. And it holds the whole
   change of each of them: none left out, wholly or in part. Files not all read prove nothing. */
async function bringsOnlyChecked(files: (commit: string) => Promise<Files | null>, merge: Compared, candidates: Map<string, EchelonCandidate>): Promise<boolean> {
  const checked = mergedCandidates(merge, candidates);
  const first = merge.parents[0];
  if (!checked || !first) return false;
  const [own, line] = await Promise.all([files(merge.sha), files(first)]);
  const changes = await Promise.all(checked.map(candidate => changeOf(files, candidate)));
  if (!own || !line || !changes.every((change): change is Change => change !== null)) return false;
  return changes.every(change => holdsWhole(own, change)) && [...new Set([...own.keys(), ...line.keys()])].every(path => keptOrChecked(path, own, line, changes));
}

async function patchGaps(ctx: PatchReader, place: Place, commit: string, results: Ready[], brought: Compared[]): Promise<Gaps> {
  const candidates = new Map(results.map(result => [result.candidate.commit, result.candidate]));
  const files = filesOf(ctx, place.repo);
  const found: Gaps = { gaps: [], merges: [] };
  for (const item of await coverage(ctx, place.repo, place.base, commit, results)) {
    const own = item.kind === 'commit' || item.kind === 'merge' ? brought.find(c => c.sha === item.commit) : undefined;
    if (item.kind === 'merge') {
      if (!own || !(await bringsOnlyChecked(files, own, candidates))) found.merges.push(item);
    } else if (!own || !(await isVersionCommit(ctx, place.repo, own, place.version))) found.gaps.push(item);
  }
  return found;
}

/* The work the patch brings over main, each of it checked, and its merges no checked candidate brought. A refusal names every
   commit no check covers and no approval lets in. */
async function patchWork(ctx: PatchReader, place: Place, commit: string): Promise<{ results: Ready[]; uncovered: UncheckedItem[] }> {
  const brought = await commitsBetween(ctx, place.repo, place.base, commit);
  if (!brought) throw refuse(409, 'repo_invalid', `The commits between ${place.repo.branch} at ${place.base} and ${commit} could not all be read. Try again.`);
  await requireNoOpenWork(ctx, place, commit, brought);
  const results = await readyResults(ctx, place, new Set(brought.map(c => c.sha)));
  const { gaps, merges } = await patchGaps(ctx, place, commit, results, brought);
  if (!gaps.length) return { results, uncovered: merges };
  throw refuse(409, 'task_invalid', `A patch brings only work of tasks that passed all their stages, the merges that brought it and the version commit, and no approval lets in more: ${uncheckedLines(gaps).join(' ')} Take that work through the stages of its task, or build ${place.branch} again without it.`);
}

const releasedOf = ({ task, commit, verdicts }: Ready): ReleasedTask => ({ taskId: task.id, number: task.number, commit, verdicts });

/* Held by the record: the same turns stand, and each task still has the candidate at the revision its checks passed. */
async function requireStill(tx: Tx, place: Place, results: Ready[]): Promise<void> {
  const { companyId, departmentId, id } = place.released;
  const released = await lastReleasedTurn(tx, companyId, departmentId!);
  const open = await openTurnOf(tx, companyId, departmentId);
  if (released?.id !== id || open?.id !== place.open.id) throw refuse(409, 'task_changed', 'A turn of your department was released meanwhile. Record the patch again.');
  for (const result of results) {
    const [route] = await tx.select({ revision: taskRoutes.revision }).from(taskRoutes).where(eq(taskRoutes.taskId, result.task.id)).for('share');
    if (route?.revision !== result.revision) throw refuse(409, 'task_changed', `#${result.task.number} changed meanwhile. Record the patch again.`);
  }
}

async function keepPatch(ctx: Reader, at: ReleaseAt, place: Place, ci: CiResult, results: Ready[], agentId: string): Promise<Release> {
  const { task, turn, commit } = at;
  const released = results.map(releasedOf);
  return ctx.db.transaction(async tx => {
    await lockCompany(tx, task.companyId);
    await requireStill(tx, place, results);
    const { approvalRequestId, canLog } = await releaseApproval(tx, at, true);
    const autonomousReleaseId = canLog ? await logAutonomous(tx, turn, task, agentId, commit, place.base, ci, released) : null;
    if (canLog && !autonomousReleaseId) throw needsPerson(task, commit, ' A checker of what it brings is no longer at work.');
    const [row] = await tx.insert(turnReleases).values({ companyId: task.companyId, turnId: turn.id, commit, baseCommitSha: place.base, ...ciColumns(ci), tasks: released, taskId: task.id, approvalRequestId, autonomousReleaseId, requestedByAgentId: agentId, covered: at.uncovered.length === 0, uncovered: uncheckedLines(at.uncovered) }).returning();
    const by = autonomousReleaseId ? ', approved by autonomous release' : '';
    await note(tx, task, { kind: 'comment', actor: { agentId }, text: `Recorded patch v${place.version} of Turn ${turn.number}: main ${place.base} goes to ${commit}${by}.`, data: { release: row!.id } });
    return row!;
  });
}

const patchView = ({ repo, version, released, open }: Place, record: Release) => ({
  release: record.id, turn: released.number, patch: `v${version}`, commit: record.commit, baseCommit: record.baseCommitSha, ci: ciView(record), approvalRequestId: record.approvalRequestId, autonomousReleaseId: record.autonomousReleaseId,
  tasks: record.tasks.map(({ number, commit, verdicts }) => ({ number, commit, verdicts })), covered: record.covered, uncovered: record.uncovered,
  next: `Fast-forward ${repo.branch} to ${record.commit} and tag it v${version}: the tag belongs to Turn ${released.number}, closes nothing and leaves Turn ${open.number} open. Then close each task it brings with report, naming as integrationCommit ${record.commit} or the commit of it that brought the task's candidate.`,
});

/* The record of a patch, asked by the holder of its release task in the department before main moves. */
export async function recordPatchRelease(ctx: PatchReader, agentId: string, companyId: string, input: PatchInput) {
  const task = await holderTask(ctx, agentId, companyId, input.task);
  const target = await releaseTarget(ctx, task, agentId);
  const place = await patchPlace(ctx, task.companyId, target, input);
  const kept = await recordedByRound(ctx, companyId, place.released.id, input.commit);
  if (kept) return patchView(place, kept);
  const { results, uncovered } = await patchWork(ctx, place, input.commit);
  const at: ReleaseAt = { task, turn: place.released, repo: place.repo, commit: input.commit, uncovered };
  await releaseApproval(ctx.db, at);
  const ci = await requireCi(ctx, place.repo, input.commit);
  if (ci.state === 'absent') return startedView(await startCi(ctx, { task, turnId: place.released.id, agentId, repo: place.repo, branch: place.branch, commit: input.commit, head: place.head }), place.released, input.commit, place.branch);
  return patchView(place, await keepPatch(ctx, at, place, ci, results, agentId));
}

/* The department's repository with its open turn, and the version the package.json of the commit names there; none where
   either could not be read. */
async function versionAt(ctx: PatchReader, task: Asker, commit: string) {
  const at = await openRelease(ctx, task);
  if (!at) return null;
  const read = await ctx.readRepoFile?.(at.repo, 'package.json', commit, 10_000);
  const version = read && !('problem' in read) ? versionNamed(read.text) : null;
  return typeof version === 'string' ? { at, version } : null;
}

/* What a patch asks a person to approve, as the card of its commit names it: its merges no checked candidate brought. None
   where the commit is no patch of the department's last release on the branch release-X.N.k its package.json names, and where
   it brings what no approval lets in, which release_turn refuses whatever a person says. */
async function uncheckedInPatch(ctx: PatchReader, task: Asker, commit: string): Promise<UncheckedItem[] | null> {
  const found = await versionAt(ctx, task, commit);
  if (!found) return null;
  try {
    const place = await patchPlace(ctx, task.companyId, found.at, { commit, branch: `release-${found.version}` });
    return (await patchWork(ctx, place, commit)).uncovered;
  } catch (error) {
    if ((error instanceof ApiError && error.status === 409) || error instanceof BranchProofUnavailable) return null;
    throw error;
  }
}

/* What the card of an approval of the commit names that no check covers: of the release of the open turn, else of a patch. */
export async function uncheckedToApprove(ctx: PatchReader, task: Asker, commit: string): Promise<UncheckedItem[] | null> {
  return await uncheckedInRelease(ctx, task, commit) ?? uncheckedInPatch(ctx, task, commit);
}
