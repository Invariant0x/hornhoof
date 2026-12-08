import type { EchelonCandidate, EchelonStep } from '@hornhoof/protocol/echelons';
import { and, desc, eq, sql } from 'drizzle-orm';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { taskEvents } from '../../db/schema.js';
import { heldLineage, type CompareResult } from '../testruns/compare.js';
import { REVIEW_SKIP_ENABLED, requireAuthorReviewSkip } from './author-check.js';
import { requiredStagesComplete } from './echelons-accept.js';
import { checkerFor, producerIdentity } from './echelons-assign.js';
import { headOfTask } from '../routing/recipients.js';
import { currentCandidate, producedCandidate } from './echelons-candidates.js';
import { reviewReplacement } from './echelons-handoff.js';
import { changedPaths, fourCommitTrees, headOfLine, holds, lineRepository, namedPaths, type LineRepository } from './echelons-main.js';
import type { Submission, submissionOperation } from './echelons-operations.js';
import type { CheckerIdentity } from './echelons-policy.js';
import { availableExecutor, requireTestsReport } from './echelons-tests.js';
import { requireTaskHead } from './echelons-update.js';
import { captureReview, exactComparison, ReviewSha, type Review } from './review-context.js';
import { changeRoute, skippedAuthorReview, type Route } from './route-records.js';
import { refuse, type Moved, type Task, type Tx, type Wake } from './state.js';
import { move } from './transitions.js';

export const ReadyTakeIn = z.object({
  candidateId: z.uuid(),
  verifiedRevision: z.number().int().positive(),
  routeRevision: z.number().int().positive(),
  branch: z.string().min(1),
  line: z.string().min(1),
  from: ReviewSha,
  baseCommit: ReviewSha,
  commit: ReviewSha,
  merges: z.array(ReviewSha).min(1),
});
export type ReadyTakeIn = z.infer<typeof ReadyTakeIn>;

type Reader = Pick<Ctx, 'db' | 'bus'> & Partial<Pick<Ctx, 'config' | 'templates' | 'readCompare' | 'readCommit' | 'readTree'>>;
type ChosenLine = { branch: string; turn: boolean };

/* The accepted ready take-in standing on the current verified candidate at the current route revision, if any. */
export async function currentReadyTakeIn(db: Db | Tx, task: Task, route: Route): Promise<ReadyTakeIn | null> {
  if (!route.state.candidateId) return null;
  const [event] = await db.select({ data: taskEvents.data }).from(taskEvents).where(and(
    eq(taskEvents.companyId, task.companyId),
    eq(taskEvents.taskId, task.id),
    eq(taskEvents.kind, 'submitted'),
    sql`${taskEvents.data} ? 'readyTakeIn'`,
  )).orderBy(desc(taskEvents.id)).limit(1);
  const parsed = ReadyTakeIn.safeParse(event?.data.readyTakeIn);
  if (!parsed.success) return null;
  const keep = parsed.data.candidateId === route.state.candidateId && parsed.data.routeRevision === route.revision;
  return keep ? parsed.data : null;
}

/* In ready, either the head holding the task or its active scoped executor may submit a take-in merge. */
export async function maySubmitReadyTakeIn(ctx: Pick<Ctx, 'db'>, task: Task, agentId: string): Promise<boolean> {
  if (task.assigneeAgentId === agentId) {
    return requireTaskHead({ db: ctx.db }, task, agentId).then(() => true, () => false);
  }
  if (task.executorAgentId !== agentId) return false;
  return (await availableExecutor(ctx.db, task)) === agentId;
}

function isMissingRef(read: Awaited<ReturnType<LineRepository['readCommit']>> | null): boolean {
  return Boolean(read && 'problem' in read && read.missing === true);
}

async function turnBranchMissing(at: LineRepository, branch: string): Promise<boolean> {
  try {
    return isMissingRef(await at.readCommit(at.repo, { branch }, 5_000));
  } catch {
    return false;
  }
}

async function verifyMainWithTurn(at: LineRepository, mergeCommit: string, turn: string | null): Promise<void> {
  if (!at.turnBranch) return;
  if (!turn) {
    if (await turnBranchMissing(at, at.turnBranch)) return;
    throw refuse(409, 'repo_invalid', `The open turn branch ${at.turnBranch} could not be read. Try again.`);
  }
  if (await holds(at, turn, mergeCommit)) return;
  throw refuse(409, 'task_changed', `${at.turnBranch} went on to ${turn}, which ${mergeCommit} does not hold. Take ${at.turnBranch} in: it takes the candidate only by fast-forward.`);
}

function headsLabel(at: LineRepository, main: string, turn: string | null): string {
  if (!at.turnBranch) return `${at.repo.branch} (${main})`;
  const turnText = turn ? `${at.turnBranch} (${turn})` : at.turnBranch;
  return `${turnText} or ${at.repo.branch} (${main})`;
}

/* The second parent of a ready take-in must be strictly the current head of the open turn or of main. */
async function currentLineHead(at: LineRepository, base: string, mergeCommit: string): Promise<ChosenLine> {
  const main = await headOfLine(at, at.repo.branch);
  if (!main) throw refuse(409, 'repo_invalid', `The main line ${at.repo.branch} could not be read. Try again.`);
  const turn = at.turnBranch ? await headOfLine(at, at.turnBranch) : null;
  if (turn && base === turn) return { branch: at.turnBranch!, turn: true };
  if (base === main) {
    await verifyMainWithTurn(at, mergeCommit, turn);
    return { branch: at.repo.branch, turn: false };
  }
  throw refuse(409, 'task_invalid', `A take-in in ready merges the current head of ${headsLabel(at, main, turn)}, not ${base}.`);
}

function exactTwoParents(compared: CompareResult | null, base: string, firstParent: string, secondParent: string, mergeSha: string): boolean {
  const lineage = compared ? heldLineage(compared, base, mergeSha) : null;
  const node = lineage?.commits?.find(commit => commit.sha === mergeSha);
  if (!node || node.parents.length !== 2) return false;
  return node.parents[0] === firstParent && node.parents[1] === secondParent;
}

async function readCheckedMerge(at: LineRepository, priorCommit: string, lineHead: string, mergeSha: string): Promise<CompareResult> {
  let fromPrior: CompareResult | null = null;
  let fromLine: CompareResult | null = null;
  try {
    [fromPrior, fromLine] = await Promise.all([
      at.readCompare(at.repo, { base: priorCommit, head: mergeSha }, 10_000),
      at.readCompare(at.repo, { base: lineHead, head: mergeSha }, 10_000),
    ]);
  } catch { /* Refused below when either comparison is missing. */ }
  if (!exactTwoParents(fromPrior, priorCommit, priorCommit, lineHead, mergeSha) || !exactTwoParents(fromLine, lineHead, priorCommit, lineHead, mergeSha)) {
    throw refuse(409, 'task_invalid', 'A take-in in ready must be a single two-parent merge whose first parent is the verified candidate and second parent is the current line head, with no extra commits.');
  }
  return fromPrior!;
}

async function touchedByTrees(
  at: LineRepository,
  commits: [string, string, string, string],
  ownPaths: readonly string[],
  line: string,
): Promise<string[]> {
  const [oldBase, newBase, priorTree, mergeTree] = await fourCommitTrees(at, commits, line);
  const allPaths = [...new Set([...priorTree.keys(), ...mergeTree.keys()])].sort();
  const beyond = allPaths.filter(path => priorTree.get(path) !== mergeTree.get(path) && oldBase.get(path) === newBase.get(path));
  if (beyond.length) throw refuse(409, 'task_invalid', `The merge changes what ${line} did not bring: ${namedPaths(beyond)}.`);
  /* A task file the line changed counts even where the merge kept the candidate's version: that drops the line's change. */
  return ownPaths.filter(path => priorTree.get(path) !== mergeTree.get(path) || oldBase.get(path) !== newBase.get(path));
}

/* Verifies that nothing outside the line and candidate changed, and returns the task files the merge or the line changed. */
async function touchedTaskFiles(
  at: LineRepository,
  parent: EchelonCandidate,
  candidate: EchelonCandidate,
  priorBase: string,
  priorCommit: string,
  line: string,
  fromPrior: CompareResult,
): Promise<string[]> {
  const extra = candidate.paths.filter(path => !parent.paths.includes(path));
  if (extra.length) throw refuse(409, 'task_invalid', `The merge changes paths outside the verified candidate's files: ${namedPaths(extra)}.`);
  const brought = await changedPaths(at, priorBase, candidate.baseCommit);
  const merged = exactComparison(fromPrior, priorCommit, candidate.commit) ? fromPrior.paths : null;
  if (!brought || !merged) return touchedByTrees(at, [priorBase, candidate.baseCommit, priorCommit, candidate.commit], parent.paths, line);
  const beyond = merged.filter(path => !brought.includes(path));
  if (beyond.length) throw refuse(409, 'task_invalid', `The merge changes what ${line} did not bring: ${namedPaths(beyond)}.`);
  return parent.paths.filter(path => merged.includes(path) || brought.includes(path));
}

const lineNote = (line: ChosenLine, from: string, to: string) =>
  line.turn ? { tookTurn: { branch: line.branch, from, to } } : { tookMain: { from, to } };

type VerifiedParent = { parent: EchelonCandidate; prior: ReadyTakeIn | null; priorBase: string; priorCommit: string; verifiedRevision: number };

async function verifiedReadyParent(ctx: Reader, task: Task, route: Route): Promise<VerifiedParent> {
  if (!REVIEW_SKIP_ENABLED && skippedAuthorReview(route.state)) throw refuse(409, 'task_invalid', 'Review is required before taking a line into this candidate.');
  if (!requiredStagesComplete(route)) throw refuse(409, 'task_invalid', 'The required stages have not verified this result.');
  const parent = await currentCandidate(ctx.db, task, route);
  const prior = await currentReadyTakeIn(ctx.db, task, route);
  const verifiedRevision = prior?.verifiedRevision ?? route.revision;
  await requireAuthorReviewSkip(ctx, task, route, parent);
  await requireTestsReport(ctx.db, task, route, parent, verifiedRevision);
  return {
    parent, prior, verifiedRevision,
    priorBase: prior ? prior.baseCommit : parent.baseCommit,
    priorCommit: prior ? prior.commit : parent.commit,
  };
}

async function recordCleanTakeIn(
  ctx: Reader,
  agentId: string,
  task: Task,
  route: Route,
  verified: VerifiedParent,
  candidate: EchelonCandidate,
  line: ChosenLine,
  review: Review,
  input: Submission,
  operation: ReturnType<typeof submissionOperation>,
): Promise<Moved> {
  const headId = await headOfTask(ctx, task);
  const merges = [...(verified.prior ? verified.prior.merges : []), candidate.commit];
  const readyTakeIn: ReadyTakeIn = {
    candidateId: verified.parent.id, verifiedRevision: verified.verifiedRevision, routeRevision: route.revision + 1,
    branch: verified.parent.branch, line: line.branch, from: verified.priorBase,
    baseCommit: candidate.baseCommit, commit: candidate.commit, merges,
  };
  const wakes: Wake[] = agentId === headId ? [] : [{ agentId: headId, taskId: task.id, why: 'reviewed' }];
  const returned = agentId === headId ? {} : { returned: true as const };
  const op = operation ? { operation } : {};
  const row = await move(ctx, task, { status: 'open', assigneeAgentId: headId, silent: 0 }, {
    kind: 'submitted', actor: { agentId }, text: input.summary, ...returned,
    data: { evidence: input.evidence, readyTakeIn, ...lineNote(line, verified.priorBase, candidate.baseCommit), ...op, routeRevision: route.revision, review },
  }, async tx => {
    await requireTestsReport(tx, task, route, verified.parent, verified.verifiedRevision);
    await changeRoute(tx, route, route.state);
  }, wakes);
  return { task: row, wakes };
}

function activatedTestsSteps(stages: EchelonStep[], owner: CheckerIdentity | null, candidateId: string): EchelonStep[] {
  const activeStep: EchelonStep = {
    stage: 'tests', status: owner ? 'active' : 'pending', ownerAgentId: owner?.agentId ?? null,
    reason: owner ? null : 'eligible_owner_required', inputCandidateId: candidateId, candidateId: null,
  };
  return stages.map(item => item.stage === 'tests' ? activeStep : item);
}

async function testsWake(ctx: Reader, task: Task, owner: CheckerIdentity | null): Promise<Wake> {
  if (owner) return { agentId: owner.agentId, taskId: task.id, why: 'assigned' };
  return { agentId: await headOfTask(ctx, task), taskId: task.id, why: 'blocked', text: 'tests needs an eligible owner with the required ability and a model not weaker than the producer.' };
}

function testsPlacement(owner: CheckerIdentity | null) {
  if (owner) return { phase: 'active' as const, set: { status: 'open' as const, assigneeAgentId: owner.agentId, silent: 0 } };
  return { phase: 'waiting' as const, set: { status: 'waiting' as const, assigneeAgentId: null, silent: 0 } };
}

function requireTestsStep(route: Route): { step: EchelonStep; ability: string } {
  const step = route.state.stages.find(item => item.stage === 'tests');
  const ability = route.state.abilities.tests;
  if (!step || !ability) throw refuse(409, 'task_invalid', 'This route has no Tests stage to check the merged task files.');
  return { step, ability };
}

async function testsHandoffState(ctx: Reader, task: Task, route: Route, candidate: EchelonCandidate) {
  if (skippedAuthorReview(route.state)) return reviewReplacement(ctx, task, route, candidate);
  const { step, ability } = requireTestsStep(route);
  const owner = await checkerFor(ctx, task, candidate.producedBy, ability, step.ownerAgentId);
  const stages = activatedTestsSteps(route.state.stages, owner, candidate.id);
  const { phase, set } = testsPlacement(owner);
  const state: Route['state'] = { ...route.state, stage: 'tests', phase, candidateId: candidate.id, assignment: owner, stages };
  return { state, set, wakes: [await testsWake(ctx, task, owner)] };
}

async function sendTakeInToTests(
  ctx: Reader,
  agentId: string,
  task: Task,
  route: Route,
  verified: VerifiedParent,
  candidate: EchelonCandidate,
  line: ChosenLine,
  touched: string[],
  review: Review,
  input: Submission,
  operation: ReturnType<typeof submissionOperation>,
): Promise<Moved> {
  const next = await testsHandoffState(ctx, task, route, candidate);
  const op = operation ? { operation } : {};
  const row = await move(ctx, task, next.set, {
    kind: 'submitted', actor: { agentId }, text: input.summary, returned: true,
    data: { evidence: input.evidence, candidate, touchedTaskPaths: touched, ...lineNote(line, verified.priorBase, candidate.baseCommit), ...op, routeRevision: route.revision, review },
  }, async tx => {
    await requireTestsReport(tx, task, route, verified.parent, verified.verifiedRevision);
    await changeRoute(tx, route, next.state);
  }, next.wakes);
  return { task: row, wakes: next.wakes };
}

/* Tests checks what a take-in changed in the task's files, and on a turn the release checks the take-in's commit once more:
   it finds no Review or Security verdict on it and leaves it to a person. A line of a sub-unit has no turn, so nothing would
   look at a change its merge brought into the task's files after Review but Tests: such a take-in is refused (#2474). */
function requireReleaseCheck(at: LineRepository, line: ChosenLine, touched: readonly string[]): void {
  if (at.turnBranch || !touched.length) return;
  throw refuse(409, 'task_invalid', `This take-in changes the task's files (${namedPaths([...touched])}) on ${line.branch}, which no turn's release checks, so it needs a fresh Review. Leave the checked candidate as it is: the head integrates it into ${line.branch} itself, or sends the task back to Review.`);
}

export async function submitReadyTakeIn(
  ctx: Reader,
  agentId: string,
  task: Task,
  route: Route,
  input: Submission,
  operation: ReturnType<typeof submissionOperation>,
): Promise<Moved> {
  if (!input.evidence.trim()) throw refuse(400, 'task_invalid', 'Record the verification output in evidence.');
  const verified = await verifiedReadyParent(ctx, task, route);
  const review = await captureReview(ctx, { ...task, executorAgentId: agentId }, input.review, verified.parent.branch);
  const producer = await producerIdentity(ctx.db, task, agentId);
  const candidate = producedCandidate({ ...route, state: { ...route.state, stage: 'development' } }, producer, review);
  if (candidate.branch !== verified.parent.branch) throw refuse(409, 'task_changed', 'Taking a line in keeps the candidate branch.');
  if (candidate.baseCommit === verified.priorBase) throw refuse(409, 'task_invalid', 'Name the newer main or turn head you took in as review.baseCommit.');
  const at = await lineRepository(ctx, task);
  const line = await currentLineHead(at, candidate.baseCommit, candidate.commit);
  const fromPrior = await readCheckedMerge(at, verified.priorCommit, candidate.baseCommit, candidate.commit);
  const touched = await touchedTaskFiles(at, verified.parent, candidate, verified.priorBase, verified.priorCommit, line.branch, fromPrior);
  requireReleaseCheck(at, line, touched);
  if (!touched.length) return recordCleanTakeIn(ctx, agentId, task, route, verified, candidate, line, review, input, operation);
  return sendTakeInToTests(ctx, agentId, task, route, verified, candidate, line, touched, review, input, operation);
}
