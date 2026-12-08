import type { EchelonCandidate } from '@hornhoof/protocol/echelons';
import type { Ctx } from '../../app.js';
import { repoAt } from '../departments/repository.js';
import { heldLineage, type CompareResult, type TreeAt } from '../testruns/compare.js';
import type { RepoAddress } from '../testruns/refs.js';
import { checkingIdentity, heldCheckingIdentity } from './echelons-assign.js';
import { currentCandidate, producedCandidate } from './echelons-candidates.js';
import type { Submission, submissionOperation } from './echelons-operations.js';
import type { CheckerIdentity } from './echelons-policy.js';
import { changeRoute, skippedAuthorReview, type Route } from './route-records.js';
import { reviewReplacement } from './echelons-handoff.js';
import { move } from './transitions.js';
import { refuse, type Moved, type Task } from './state.js';
import { captureReview, exactComparison, type Review } from './review-context.js';
import { openTurnOf } from './turn-department.js';

/* A candidate whose own change passed and that only needs the main line, or the open turn of its department, stays at
   Tests: its owner merges that line into the candidate's branch, hands the merge in here and checks it again. The turn
   takes a result only by fast-forward, so a candidate whose turn went on takes the turn in this way before it is accepted. */

type Reader = Pick<Ctx, 'db' | 'bus'> & Partial<Pick<Ctx, 'config' | 'templates' | 'readCompare' | 'readCommit' | 'readTree'>>;
export type LineRepository = { readCompare: NonNullable<Reader['readCompare']>; readCommit: NonNullable<Reader['readCommit']>; readTree: Reader['readTree']; repo: RepoAddress & { branch: string }; turnBranch: string | null };

/* The paths from base to head, when head holds base: null where GitHub listed only part of them, as it does past 300 files,
   which proves the line and no change. Anything else proves nothing. */
export async function changedPaths(at: LineRepository, base: string, head: string): Promise<string[] | null> {
  let compared: CompareResult | null = null;
  try { compared = await at.readCompare(at.repo, { base, head }, 10_000); }
  catch { /* An unreadable comparison is refused below. */ }
  if (!compared || !heldLineage(compared, base, head)) throw refuse(409, 'task_changed', `${head} does not hold ${base}, or the change between them could not be read.`);
  return exactComparison(compared, base, head) ? compared.paths : null;
}

/* Where head holds base, however many files lie between them; an unreadable comparison holds nothing. */
export async function holds(at: LineRepository, base: string, head: string): Promise<boolean> {
  if (base === head) return true;
  try { return !!heldLineage(await at.readCompare(at.repo, { base, head }, 10_000), base, head); }
  catch { return false; }
}

/* What each file and submodule of a commit holds, by path, or the commit where GitHub could not name them all. */
export async function filesAt(at: LineRepository, commit: string): Promise<Map<string, string> | string> {
  let tree: TreeAt | null = null;
  try { tree = at.readTree ? await at.readTree(at.repo, commit, 10_000) : null; }
  catch { /* An unreadable tree names nothing. */ }
  if (!tree?.complete || !tree.entries) return commit;
  return new Map(tree.entries.map(entry => [entry.path, `${entry.type} ${entry.mode} ${entry.sha}`]));
}

export async function fourCommitTrees(
  at: LineRepository,
  commits: [string, string, string, string],
  line: string,
): Promise<[Map<string, string>, Map<string, string>, Map<string, string>, Map<string, string>]> {
  const read = await Promise.all(commits.map(commit => filesAt(at, commit)));
  const unread = read.find(files => typeof files === 'string');
  if (unread !== undefined) throw refuse(409, 'task_changed', `GitHub lists at most 300 files of a comparison, and the files of ${unread} could not be read whole, so it cannot be proved that the merge brings only ${line}. Try again.`);
  return read as [Map<string, string>, Map<string, string>, Map<string, string>, Map<string, string>];
}

/* The paths the merge changes that the line did not bring, from the files of the four commits: what the merge holds other
   than the candidate it replaces, where the new base holds the same as the old one. A tree GitHub cut short proves nothing. */
async function beyondByFiles(at: LineRepository, parent: EchelonCandidate, candidate: EchelonCandidate, line: string): Promise<string[]> {
  const [oldBase, newBase, oldCommit, newCommit] = await fourCommitTrees(at, [parent.baseCommit, candidate.baseCommit, parent.commit, candidate.commit], line);
  const paths = [...new Set([...oldCommit.keys(), ...newCommit.keys()])].sort();
  return paths.filter(path => oldCommit.get(path) !== newCommit.get(path) && oldBase.get(path) === newBase.get(path));
}

/* The head of a line as the repository says it now, or null where it cannot say. A tag of its name is no line. */
export async function headOfLine(at: LineRepository, branch: string): Promise<string | null> {
  try {
    const head = await at.readCommit(at.repo, { branch }, 5_000);
    return 'problem' in head || head.branch !== branch || head.tag ? null : head.commitSha;
  } catch { return null; }
}

/* Why neither line holds the base, naming the turn's head where it could be read. */
function offTheLines(at: LineRepository, base: string, main: string, turn: string | null) {
  const off = `${main} does not hold ${base}, or the change between them could not be read`;
  if (!at.turnBranch) return refuse(409, 'task_changed', `${off}.`);
  const where = turn ? ` at ${turn}` : ', which could not be read';
  return refuse(409, 'task_changed', `${off}; nor does ${at.turnBranch}${where}. Take in the main line or ${at.turnBranch}, and name the commit you took in as review.baseCommit.`);
}

type Held = { branch: string; head: string; turn: boolean };
type Heads = { main: string; turn: string | null };

/* The line that holds base as the repository says it now: the main line where its head holds it, else the open turn of the
   task's department where its head does, however many files lie between them. Where neither does, or could not tell, the
   heads it read. A turn of another department is no line of this task. */
async function lineHolding(at: LineRepository, base: string): Promise<Held | Heads> {
  const main = await headOfLine(at, at.repo.branch);
  if (!main) throw refuse(409, 'repo_invalid', `The main line ${at.repo.branch} could not be read. Try again.`);
  if (await holds(at, base, main)) return { branch: at.repo.branch, head: main, turn: false };
  const turn = at.turnBranch ? await headOfLine(at, at.turnBranch) : null;
  if (at.turnBranch && turn && (await holds(at, base, turn))) return { branch: at.turnBranch, head: turn, turn: true };
  return { main, turn };
}

/* The line the merge took in: the main line where it holds the new base, else the open turn of the task's department where
   that holds it. The merge then holds the turn's head as well, as the turn takes the candidate only by fast-forward. */
async function lineTaken(at: LineRepository, base: string, commit: string): Promise<{ branch: string; turn: boolean }> {
  const line = await lineHolding(at, base);
  if (!('branch' in line)) throw offTheLines(at, base, line.main, line.turn);
  if (line.turn && !(await holds(at, line.head, commit))) throw refuse(409, 'task_changed', `${line.branch} went on to ${line.head}, which ${commit} does not hold. Take ${line.branch} in again: it takes the candidate only by fast-forward.`);
  return { branch: line.branch, turn: line.turn };
}

/* Why a candidate may not start from base: neither line its department releases holds it, so the commits between that line
   and base would reach the turn with the candidate, and from there main, though no stage saw them. */
function unreleasedBase(at: LineRepository, base: string, heads: Heads) {
  const turn = !at.turnBranch ? '' : heads.turn ? ` nor ${at.turnBranch} at ${heads.turn}` : ` nor ${at.turnBranch}, which could not be read,`;
  const lines = at.turnBranch ? `${at.repo.branch} or ${at.turnBranch}` : at.repo.branch;
  return refuse(409, 'task_invalid', `Neither ${at.repo.branch} at ${heads.main}${turn} holds the base ${base}, or that could not be read. Review, Security and Tests see only the change after the base, so the commits between ${lines} and ${base} would join the turn with this candidate unchecked. Name as review.baseCommit the commit of ${lines} the branch starts from: commits of the branch's own under it are part of the change.`);
}

type ComparedNode = { sha: string; parents: string[] };

const noMergedLine = () => refuse(409, 'task_changed', 'A repair must keep the assigned branch and original candidate base, or merge a newer main or turn commit into the candidate.');

function validRepairCommit(
  commit: ComparedNode,
  ownAdded: ReadonlySet<string>,
  overSet: ReadonlySet<string>,
  newBase: string,
  line: string,
): boolean {
  const [first, second] = commit.parents;
  if (!first || commit.parents.length > 2 || !ownAdded.has(first)) {
    throw refuse(409, 'task_invalid', `The repair includes unreviewed commit ${commit.sha} outside the candidate and ${line}.`);
  }
  if (!second) return false;
  if (overSet.has(second)) {
    throw refuse(409, 'task_invalid', `The repair merges unreviewed commit ${second} that ${newBase} on ${line} does not hold.`);
  }
  return true;
}

function verifyMergedRepairChain(
  priorCommit: string,
  afterPrior: ComparedNode[] | undefined,
  overNewBase: ComparedNode[] | undefined,
  newBase: string,
  line: string,
): void {
  if (!afterPrior?.length || !overNewBase) throw noMergedLine();
  const overSet = new Set(overNewBase.map(commit => commit.sha));
  const ownAdded = new Set<string>([priorCommit]);
  let mergedLine = false;
  for (const commit of afterPrior.filter(node => overSet.has(node.sha))) {
    if (validRepairCommit(commit, ownAdded, overSet, newBase, line)) mergedLine = true;
    ownAdded.add(commit.sha);
  }
  if (!mergedLine) throw noMergedLine();
}

async function readLineage(at: LineRepository, base: string, head: string) {
  try {
    const compared = await at.readCompare(at.repo, { base, head }, 10_000);
    return heldLineage(compared, base, head);
  } catch {
    return null;
  }
}

/* A repair that merged a newer main or open-turn commit advances its base to that commit once the line holds it, it holds
   the prior base, and every added commit outside the new base extends the prior candidate with only merges from that base. */
export async function requireAdvancedRepairBase(
  ctx: Reader,
  task: Task,
  parent: EchelonCandidate,
  candidate: EchelonCandidate,
  afterPrior: ComparedNode[] | undefined,
): Promise<Record<string, unknown>> {
  if (candidate.baseCommit === parent.commit) throw noMergedLine();
  const at = await lineRepository(ctx, task);
  const line = await lineHolding(at, candidate.baseCommit);
  if (!('branch' in line)) throw unreleasedBase(at, candidate.baseCommit, line);
  if (!(await holds(at, parent.baseCommit, candidate.baseCommit))) {
    throw refuse(409, 'task_changed', `${candidate.baseCommit} does not hold the original candidate base ${parent.baseCommit}.`);
  }
  const overLineage = await readLineage(at, candidate.baseCommit, candidate.commit);
  if (!overLineage) throw refuse(409, 'task_changed', `The change from ${candidate.baseCommit} to ${candidate.commit} could not be verified.`);
  verifyMergedRepairChain(parent.commit, afterPrior, overLineage.commits, candidate.baseCommit, line.branch);
  const moved = { from: parent.baseCommit, to: candidate.baseCommit };
  return line.turn ? { tookTurn: { branch: line.branch, ...moved } } : { tookMain: moved };
}

async function readRepairComparison(
  ctx: Pick<Ctx, 'db'> & Partial<Pick<Ctx, 'config' | 'readCompare'>>,
  task: Task,
  base: string,
  head: string,
): Promise<CompareResult | null> {
  if (!ctx.config || !ctx.readCompare) throw refuse(409, 'task_changed', 'The repair ancestry cannot be verified.');
  const found = await repoAt({ db: ctx.db, config: ctx.config }, [task.productId, task.departmentId]);
  if (!found) return null;
  try { return await ctx.readCompare(found.repo, { base, head }, 10_000); }
  catch { return null; }
}

/* A repair extends the assigned branch while keeping the full change relative to the original base, or shifts the base to a
   newer main or open-turn commit merged into the candidate. */
export async function requireRepairHistory(
  ctx: Reader,
  task: Task,
  parent: EchelonCandidate,
  candidate: EchelonCandidate,
): Promise<Record<string, unknown>> {
  if (candidate.branch !== parent.branch) throw refuse(409, 'task_changed', `A repair must keep the assigned branch ${parent.branch}.`);
  const compared = await readRepairComparison(ctx, task, parent.commit, candidate.commit);
  const lineage = compared ? heldLineage(compared, parent.commit, candidate.commit) : null;
  if (!lineage) throw refuse(409, 'task_changed', 'The repair must include the assigned candidate commit.');
  if (candidate.baseCommit === parent.baseCommit) return {};
  return requireAdvancedRepairBase(ctx, task, parent, candidate, lineage.commits);
}

/* A candidate starts from a line its department releases: the head of the main line or of the open turn of the task's
   department, or a commit one of them holds. Its checks see only what comes after the base. */
export async function requireBaseOnLine(ctx: Reader, task: Task, base: string): Promise<void> {
  const at = await lineRepository(ctx, task);
  const line = await lineHolding(at, base);
  if (!('branch' in line)) throw unreleasedBase(at, base, line);
}

/* The open turn of the task's own department, which its results join: none for a product or a part of a department that
   keeps a repository of its own, whose results go to its main line. */
async function turnBranchOf(ctx: Reader, task: Task, department: { id: string; parentId: string | null }): Promise<string | null> {
  if (department.parentId) return null;
  const turn = await openTurnOf(ctx.db, task.companyId, department.id);
  return turn ? `turn-${turn.number}` : null;
}

export async function lineRepository(ctx: Reader, task: Task): Promise<LineRepository> {
  const found = ctx.config ? await repoAt({ db: ctx.db, config: ctx.config }, [task.productId, task.departmentId]) : null;
  if (!found || !ctx.readCompare || !ctx.readCommit) throw refuse(409, 'repo_invalid', 'The repository cannot be read here, so taking the main line in cannot be verified.');
  return { readCompare: ctx.readCompare, readCommit: ctx.readCommit, readTree: ctx.readTree, repo: found.repo, turnBranch: await turnBranchOf(ctx, task, found.department) };
}

/* Paths for a message: the first twenty, and how many more. */
export const namedPaths = (paths: string[]): string => paths.length > 20 ? `${paths.slice(0, 20).join(', ')} and ${paths.length - 20} more` : paths.join(', ');

/* The merge keeps the branch and the candidate it replaces, its base moves along the line it took in, and it changes nothing
   that line did not bring: a base off the line would hide the candidate's own change from the checks. Where GitHub lists
   every file of both comparisons their paths prove it; where it cuts either short, the files of the four commits do. */
async function requireLineTaken(ctx: Reader, task: Task, parent: EchelonCandidate, candidate: EchelonCandidate): Promise<Record<string, unknown>> {
  if (candidate.branch !== parent.branch) throw refuse(409, 'task_changed', 'Taking the main line in keeps the candidate branch.');
  if (candidate.baseCommit === parent.baseCommit) throw refuse(409, 'task_invalid', 'Name the newer main or turn commit you took in as review.baseCommit.');
  const at = await lineRepository(ctx, task);
  const brought = await changedPaths(at, parent.baseCommit, candidate.baseCommit);
  const line = await lineTaken(at, candidate.baseCommit, candidate.commit);
  const merged = await changedPaths(at, parent.commit, candidate.commit);
  const beyond = brought && merged ? merged.filter(path => !brought.includes(path)) : await beyondByFiles(at, parent, candidate, line.branch);
  if (beyond.length) throw refuse(409, 'task_invalid', `The merge changes what ${line.branch} did not bring: ${namedPaths(beyond)}. Take in only ${line.branch}; a failed check of the candidate's own change is reported with done false.`);
  const moved = { from: parent.baseCommit, to: candidate.baseCommit };
  return line.turn ? { tookTurn: { branch: line.branch, ...moved } } : { tookMain: moved };
}

export async function keepCandidateAtTests(
  ctx: Reader,
  agentId: string,
  task: Task,
  route: Route,
  parent: EchelonCandidate,
  identity: CheckerIdentity,
  candidate: EchelonCandidate,
  review: Review,
  input: Submission,
  operation: ReturnType<typeof submissionOperation>,
  detail: Record<string, unknown>,
): Promise<Moved> {
  const reviewAgain = skippedAuthorReview(route.state) ? await reviewReplacement(ctx, task, route, candidate) : null;
  const row = await move(ctx, task, reviewAgain?.set ?? { silent: 0 }, {
    kind: 'submitted', actor: { agentId }, text: input.summary,
    data: { evidence: input.evidence, candidate, ...detail, ...(operation ? { operation } : {}), routeRevision: route.revision, review },
  }, async tx => {
    await heldCheckingIdentity(tx, task, route, parent, identity);
    await changeRoute(tx, route, reviewAgain?.state ?? { ...route.state, candidateId: candidate.id, assignment: identity });
  }, reviewAgain?.wakes);
  return { task: row, wakes: reviewAgain?.wakes ?? [] };
}

export async function takeMainAtTests(ctx: Reader, agentId: string, task: Task, route: Route, input: Submission, operation: ReturnType<typeof submissionOperation>): Promise<Moved> {
  const parent = await currentCandidate(ctx.db, task, route);
  const identity = await checkingIdentity(ctx, task, route, parent);
  const review = await captureReview(ctx, { ...task, executorAgentId: agentId }, input.review, parent.branch);
  const candidate = producedCandidate(route, identity, review);
  const taken = await requireLineTaken(ctx, task, parent, candidate);
  return keepCandidateAtTests(ctx, agentId, task, route, parent, identity, candidate, review, input, operation, taken);
}
