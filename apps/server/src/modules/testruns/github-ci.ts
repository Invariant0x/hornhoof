import { z } from 'zod';
import { Absent, PER_PAGE, Sha, Unread, WorkflowRun, defaultBranchOf, everyPage, jsonOf, linkOf, shown, type Json, type Run } from './github-api.js';
import { NAME_IT, isFullRun, releaseWorkflowOf } from './github-workflow.js';
import { githubName, GitHubRateLimited, type GitHubLimits, type RateLimit } from './github-limit.js';
import type { RepoAddress } from './refs.js';

/* What the repository's own CI says of one exact commit. CI here is the full runs of the repository's release workflow on that sha
   (github-workflow.ts: the workflow a person named in the repository settings, and what makes a run a full one), read from
   GitHub's API with the repository's token, and the jobs of each. Commit statuses, the check runs of other apps, the runs of any
   other workflow and the runs of the release workflow that a mark or an earlier commit may have narrowed are never counted:
   any token with write access can post a status, start another workflow or a narrowed run, so none of them proves a thing. The
   server decides from this answer, never from a caller's word.
   green: every full run of the release workflow on the commit finished, every job of each finished, no test job was skipped, none
   failed and one at least succeeded; checks counts the jobs that succeeded. red and pending name the first run or job that
   stopped it, with its link; a test job that was skipped, as Images does where a status says the tests passed, is red. idle:
   runs finished and no job succeeded, as all were skipped. absent: no full run of the release workflow is on the commit yet.
   stripped: the commit keeps no workflow file while CI is configured or evidenced, so no run can come. unnamed: no release workflow
   is named in the repository settings, or the one named is not an active workflow. none: the repository has no CI at all.
   unsupported: not on github.com, the only host read here. unread: GitHub did not answer, or answered what cannot be trusted.
   limited: the account's request limit is used up. */
export type CiAt =
  | { state: 'none'; why: string }
  | { state: 'green'; checks: number }
  | { state: 'red'; check: string; url: string | null; outcome: string }
  | { state: 'pending'; check: string; url: string | null; outcome: string }
  | { state: 'idle'; checks: number }
  | { state: 'absent' }
  | { state: 'stripped'; branch: string }
  | { state: 'unnamed'; why: string }
  | { state: 'unsupported'; why: string }
  | { state: 'unread'; why: string }
  | { state: 'limited'; limit: RateLimit };
export type CiReader = (repo: RepoAddress, commit: string, timeoutMs?: number) => Promise<CiAt>;

const READ_MS = 10_000;

const Job = z.object({
  id: z.number().int().positive(),
  run_id: z.number().int().positive(),
  run_attempt: z.number().int().positive().optional(),
  name: z.string().min(1),
  head_sha: Sha,
  status: z.string().min(1),
  conclusion: z.string().nullable(),
  html_url: z.string().nullable().optional(),
});
const JobsPage = z.object({ total_count: z.number().int().nonnegative(), jobs: z.array(Job) });
const Reported = z.object({ total_count: z.number().int().nonnegative() });
const RunsPage = Reported.extend({ workflow_runs: z.array(WorkflowRun) });
const ChecksReported = Reported.extend({ check_runs: z.array(z.object({ head_sha: Sha })) })
  .refine(({ total_count, check_runs }) => check_runs.length === Math.min(total_count, 1));
/* Read a whole page of contexts, so a second one shows in the list whatever total_count counts. */
const StatusReported = Reported.extend({ sha: Sha, statuses: z.array(z.object({ context: z.string().min(1) })) })
  .refine(({ total_count, statuses }) => statuses.length === Math.min(total_count, PER_PAGE));
const RegisteredWorkflows = Reported.extend({ workflows: z.array(z.object({ id: z.number().int().positive() })) })
  .refine(({ total_count, workflows }) => workflows.length === Math.min(total_count, 1));
const Workflows = z.array(z.object({ type: z.enum(['file', 'dir', 'symlink', 'submodule']), name: z.string().min(1) }));
const CommitTree = z.object({ sha: Sha, tree: z.object({ sha: Sha }) });
const GitTree = z.object({
  sha: Sha,
  truncated: z.literal(false),
  tree: z.array(z.object({ path: z.string().min(1), type: z.enum(['blob', 'tree', 'commit']), sha: Sha })),
});

type JobOf = z.infer<typeof Job>;
type Stopped = { check: string; url: string | null; outcome: string };
type Settled = { ok: 'yes'; jobs: number } | { ok: 'skip'; jobs: number } | ({ ok: 'red' } & Stopped) | ({ ok: 'pending' } & Stopped);

/* A conclusion that is no fault: neutral and skipped ones ran nothing that failed, and count for no success. */
const NO_FAULT = new Set(['neutral', 'skipped']);

/* The job that runs a repository's tests: named test or tests, with or without the matrix a workflow adds, as test (1). A
   workflow that skips it, as a status that says the tests passed can make it, has proved nothing of the commit's tests. */
const TEST_JOB = /^tests?(?: \(.*\))?$/i;

/* Every job of one run, the latest attempt's, each of the run and the commit asked. */
async function jobsOf(json: Json, repo: RepoAddress, name: string, run: Run, timeoutMs: number): Promise<JobOf[]> {
  const jobs = await everyPage('jobs', async page => {
    const parsed = JobsPage.safeParse(await json(repo, name, `actions/runs/${run.id}/jobs?filter=latest&per_page=${PER_PAGE}&page=${page}`, timeoutMs));
    return parsed.success ? { total: parsed.data.total_count, items: parsed.data.jobs } : null;
  });
  if (jobs.some(job => job.run_id !== run.id || job.head_sha !== run.head_sha || (job.run_attempt !== undefined && job.run_attempt !== run.run_attempt))) {
    throw new Unread(`a job of the workflow run ${run.id} is of another run or commit`);
  }
  return jobs;
}

const runName = (run: Run): string => shown(run.name || run.path || `workflow run ${run.id}`);

function settleJob(run: Run, job: JobOf): Settled {
  const at = { check: shown(`${runName(run)} / ${job.name}`), url: linkOf(job.html_url) };
  if (job.status !== 'completed') return { ok: 'pending', ...at, outcome: job.status };
  if (job.conclusion === 'success') return { ok: 'yes', jobs: 1 };
  if (job.conclusion === 'skipped' && TEST_JOB.test(job.name)) return { ok: 'red', ...at, outcome: 'skipped' };
  if (job.conclusion && NO_FAULT.has(job.conclusion)) return { ok: 'skip', jobs: 1 };
  return { ok: 'red', ...at, outcome: job.conclusion ?? 'no conclusion' };
}

/* What every job of a run that finished with success says: all of them finished, none failed. A run with no job listed has
   a job missing. */
function settleJobs(run: Run, jobs: JobOf[]): Settled[] {
  if (!jobs.length) return [{ ok: 'pending', check: runName(run), url: linkOf(run.html_url), outcome: 'no job of it has reported' }];
  return jobs.map(job => settleJob(run, job));
}

/* A run on its own: pending until it finished, red unless it ended with success, skipped or neutral. Only a run that ended
   with success is read job by job. */
async function settleRun(json: Json, repo: RepoAddress, name: string, run: Run, timeoutMs: number): Promise<Settled[]> {
  const at = { check: runName(run), url: linkOf(run.html_url) };
  if (run.status !== 'completed') return [{ ok: 'pending', ...at, outcome: run.status }];
  if (run.conclusion === 'success') return settleJobs(run, await jobsOf(json, repo, name, run, timeoutMs));
  if (run.conclusion && NO_FAULT.has(run.conclusion)) return [{ ok: 'skip', jobs: 1 }];
  return [{ ok: 'red', ...at, outcome: run.conclusion ?? 'no conclusion' }];
}

function verdict(settled: Settled[]): CiAt {
  const red = settled.find((s): s is { ok: 'red' } & Stopped => s.ok === 'red');
  if (red) return { state: 'red', check: red.check, url: red.url, outcome: red.outcome };
  const pending = settled.find((s): s is { ok: 'pending' } & Stopped => s.ok === 'pending');
  if (pending) return { state: 'pending', check: pending.check, url: pending.url, outcome: pending.outcome };
  const passed = settled.reduce((sum, s) => sum + (s.ok === 'yes' ? s.jobs : 0), 0);
  return passed > 0 ? { state: 'green', checks: passed } : { state: 'idle', checks: settled.length };
}

/* A run with a head from a fork cannot prove a full run here, but it is still evidence that Actions ran in this repository. */
async function ciRunsAt(json: Json, repo: RepoAddress, name: string, commit: string, timeoutMs: number): Promise<Run[]> {
  const parsed = RunsPage.safeParse(await json(repo, name, `actions/runs?head_sha=${commit}&per_page=${PER_PAGE}&page=1`, timeoutMs));
  if (!parsed.success || parsed.data.workflow_runs.length !== parsed.data.total_count) throw new Unread('its list of workflow runs was incomplete');
  if (parsed.data.total_count > PER_PAGE) throw new Unread('it has more workflow runs than are read');
  if (parsed.data.workflow_runs.some(run => run.head_sha !== commit || run.repository.full_name.toLowerCase() !== name.toLowerCase())) {
    throw new Unread('a workflow run names another repository or commit');
  }
  return parsed.data.workflow_runs;
}

async function readTree(json: Json, repo: RepoAddress, name: string, sha: string, timeoutMs: number) {
  const parsed = GitTree.safeParse(await json(repo, name, `git/trees/${sha}`, timeoutMs));
  if (!parsed.success || parsed.data.sha !== sha) throw new Unread('its Git tree was incomplete or of another object');
  return parsed.data.tree;
}

/* Contents may return 404 when access is missing. Confirm that the path is absent in the exact commit's Git tree. */
async function confirmNoWorkflowDirectory(json: Json, repo: RepoAddress, name: string, commit: string, timeoutMs: number): Promise<void> {
  const parsed = CommitTree.safeParse(await json(repo, name, `git/commits/${commit}`, timeoutMs));
  if (!parsed.success || parsed.data.sha !== commit) throw new Unread('its Git commit could not be confirmed');
  const root = await readTree(json, repo, name, parsed.data.tree.sha, timeoutMs);
  const github = root.find(entry => entry.path === '.github');
  if (!github) return;
  if (github.type === 'tree') {
    const folder = await readTree(json, repo, name, github.sha, timeoutMs);
    if (!folder.some(entry => entry.path === 'workflows')) return;
  }
  throw new Unread('its workflow directory could not be confirmed absent');
}

/* Whether the repository keeps workflow files at the commit: a commit with no run yet, in a repository whose workflows have
   not run on it, is not a commit with no CI. */
async function hasWorkflows(json: Json, repo: RepoAddress, name: string, commit: string, timeoutMs: number): Promise<boolean> {
  try {
    const parsed = Workflows.safeParse(await json(repo, name, `contents/.github/workflows?ref=${commit}`, timeoutMs));
    if (!parsed.success) throw new Unread('its list of workflows was not readable');
    /* A symlink or a submodule entry named as a workflow is taken for one: what GitHub runs of it is not read here. */
    if (parsed.data.some(file => file.type !== 'dir' && /\.ya?ml$/i.test(file.name))) return true;
    /* Git keeps no empty folder, so a listing with nothing in it contradicts the folder it lists. */
    if (parsed.data.length === 0) throw new Unread('its workflow directory listing was empty');
    if (parsed.data.length >= 1_000) throw new Unread('its workflow directory listing may be incomplete');
    return false;
  } catch (error) {
    if (!(error instanceof Absent)) throw error;
    await confirmNoWorkflowDirectory(json, repo, name, commit, timeoutMs);
    return false;
  }
}

/* A check or an outside status on either commit is evidence of CI. A lone hornhoof/tests status is a mark Hornhoof's
   own test runner can leave on any GitHub repository. The combined status lists the latest status of each context. */
async function hasReportedCi(json: Json, repo: RepoAddress, name: string, head: string, timeoutMs: number): Promise<boolean> {
  const checks = ChecksReported.safeParse(await json(repo, name, `commits/${head}/check-runs?filter=latest&per_page=1`, timeoutMs));
  if (!checks.success || checks.data.check_runs.some(check => check.head_sha !== head)) throw new Unread('its reported checks were not readable');
  const statuses = StatusReported.safeParse(await json(repo, name, `commits/${head}/status?per_page=${PER_PAGE}`, timeoutMs));
  if (!statuses.success || statuses.data.sha !== head) throw new Unread('its reported statuses were not readable');
  return checks.data.total_count > 0 || statuses.data.total_count > 1 || statuses.data.statuses.some(status => status.context !== 'hornhoof/tests');
}

/* Workflow files, runs or registrations keep the deletion guard in place even without a status on the default branch. */
async function defaultHasCi(json: Json, repo: RepoAddress, name: string, head: string, timeoutMs: number): Promise<boolean> {
  if (await hasWorkflows(json, repo, name, head, timeoutMs)) return true;
  if ((await ciRunsAt(json, repo, name, head, timeoutMs)).length > 0) return true;
  const registered = RegisteredWorkflows.safeParse(await json(repo, name, 'actions/workflows?per_page=1', timeoutMs));
  if (!registered.success) throw new Unread('its list of registered workflows was incomplete');
  return registered.data.total_count > 0 || await hasReportedCi(json, repo, name, head, timeoutMs);
}

/* Without an eligible run, allow release without CI only if both commits and the workflow registry show no CI. */
async function withoutRun(json: Json, repo: RepoAddress, name: string, commit: string, reportedRuns: boolean, timeoutMs: number): Promise<CiAt> {
  const configured = Boolean(repo.releaseWorkflow?.trim());
  if (await hasWorkflows(json, repo, name, commit, timeoutMs)) return configured ? { state: 'absent' } : { state: 'unnamed', why: NAME_IT };
  const main = await defaultBranchOf(json, repo, name, timeoutMs);
  if (configured || await defaultHasCi(json, repo, name, main.head, timeoutMs)) return { state: 'stripped', branch: shown(main.branch) };
  if (reportedRuns || (commit !== main.head && await hasReportedCi(json, repo, name, commit, timeoutMs))) return { state: 'unnamed', why: NAME_IT };
  return { state: 'none', why: 'no release workflow is configured and the repository shows no evidence of CI' };
}

/* What the full runs of the release workflow on a commit say. Its other runs, and every run of any other workflow, are set aside:
   they prove nothing and block nothing, and with none of the release workflow's full runs the commit has no run yet. */
async function ofReleaseWorkflow(json: Json, repo: RepoAddress, name: string, runs: Run[], timeoutMs: number): Promise<CiAt> {
  const chosen = await releaseWorkflowOf(json, repo, name, timeoutMs);
  if ('no' in chosen) return { state: 'unnamed', why: chosen.no };
  const own = runs.filter(run => run.workflow_id === chosen.workflow.id && isFullRun(run));
  if (!own.length) return { state: 'absent' };
  return verdict((await Promise.all(own.map(run => settleRun(json, repo, name, run, timeoutMs)))).flat());
}

async function ciAt(json: Json, repo: RepoAddress, commit: string, timeoutMs: number): Promise<CiAt> {
  if (!Sha.safeParse(commit).success) return { state: 'unread', why: 'the commit is not a full commit id' };
  const name = githubName(repo.url);
  if (!name) return { state: 'unsupported', why: 'the repository is not on github.com, the only host whose CI is read' };
  try {
    const reported = await ciRunsAt(json, repo, name, commit, timeoutMs);
    const own = reported.filter(run => !run.head_repository || run.head_repository.full_name.toLowerCase() === name.toLowerCase());
    return own.length ? await ofReleaseWorkflow(json, repo, name, own, timeoutMs) : await withoutRun(json, repo, name, commit, reported.length > 0, timeoutMs);
  } catch (error) {
    if (error instanceof GitHubRateLimited) return { state: 'limited', limit: error.limit };
    if (error instanceof Unread) return { state: 'unread', why: error.message };
    return { state: 'unread', why: "GitHub didn't answer while its checks were read" };
  }
}

/* The reader of a server: its request limit is shared with every other GitHub reader of the server. */
export function githubCiReader(limits?: GitHubLimits): CiReader {
  const json = jsonOf(limits);
  return (repo, commit, timeout = READ_MS) => ciAt(json, repo, commit, timeout);
}

export const readCi = githubCiReader();
