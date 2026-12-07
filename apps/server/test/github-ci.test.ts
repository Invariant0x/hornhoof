import { afterEach, describe, expect, it, vi } from 'vitest';
import { githubCiReader } from '../src/modules/testruns/github-ci.js';
import { GitHubLimits } from '../src/modules/testruns/github-limit.js';

const COMMIT = 'c'.repeat(40);
const DEFAULT = 'a'.repeat(40);
const WORKFLOW = '.github/workflows/ci.yml';
const REPO = { url: 'https://github.com/acme/shop.git', token: 'ghp_synthetic_token_for_tests_only', releaseWorkflow: WORKFLOW };
const RESET_UNIX = 1_795_529_400; // 2026-11-24T14:10:00.000Z
const RUNS_AT_COMMIT = `actions/runs?head_sha=${COMMIT}&per_page=100&page=1`;

type Answer = { status?: number; body?: unknown; headers?: Record<string, string> };
type Called = { path: string; init: RequestInit };

/* GitHub as these tests say it is: each request's path after /repos/acme/shop goes to one function. */
function github(answer: (path: string) => Answer | undefined) {
  const called: Called[] = [];
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    const path = new URL(url).pathname.replace(/^\/repos\/acme\/shop\/?/, '') + new URL(url).search;
    called.push({ path, init });
    const said = answer(path) ?? { status: 404, body: { message: 'Not Found' } };
    return new Response(JSON.stringify(said.body ?? {}), { status: said.status ?? 200, headers: said.headers });
  });
  return called;
}

/* A run of the release workflow as the server starts it: by hand with the input full, which the workflow's run-name ends with
   (full run). A run of any other kind says so in extra. */
const run = (id: number, name: string, extra: Record<string, unknown> = {}) => ({
  id, name, workflow_id: 1, event: 'workflow_dispatch', display_title: `${name} (full run)`, head_sha: COMMIT, status: 'completed', conclusion: 'success', run_attempt: 1,
  html_url: `https://github.com/acme/shop/actions/runs/${id}`, repository: { full_name: 'acme/shop' }, head_repository: { full_name: 'acme/shop' }, ...extra,
});
const job = (id: number, runId: number, name: string, extra: Record<string, unknown> = {}) => ({
  id, run_id: runId, run_attempt: 1, name, head_sha: COMMIT, status: 'completed', conclusion: 'success',
  html_url: `https://github.com/acme/shop/actions/runs/${runId}/job/${id}`, ...extra,
});
const runsPage = (workflow_runs: unknown[], total = workflow_runs.length) => ({ total_count: total, workflow_runs });
const jobsPage = (jobs: unknown[], total = jobs.length) => ({ total_count: total, jobs });
type Listed = { run: ReturnType<typeof run>; jobs?: unknown[] };

type Wf = { id: number; name: string; path: string; state: string };
const wf = (id: number, name: string, extra: Partial<Wf> = {}): Wf => ({ id, name, state: 'active', path: `.github/workflows/${name.toLowerCase().replace(/ /g, '-')}.yml`, ...extra });
type Setup = { workflows?: Wf[] };

/* What GitHub says of the workflow the repository settings name, asked by its file name: by default one, CI. Nothing else is read
   to tell which workflow releases, so nothing else is answered. */
const discovery = (setup: Setup = {}) => (path: string): Answer | undefined => {
  const file = /^actions\/workflows\/([^/?]+)$/.exec(path)?.[1];
  const found = file ? (setup.workflows ?? [wf(1, 'CI')]).find(w => w.path.endsWith(`/${decodeURIComponent(file)}`)) : undefined;
  return found ? { body: found } : undefined;
};

/* A repository whose commit has the workflow runs given, each with the jobs listed for it, and the release workflow its setup says. */
const actions = (listed: Listed[], setup: Setup = {}) => (path: string): Answer | undefined => {
  if (path === RUNS_AT_COMMIT) return { body: runsPage(listed.map(l => l.run)) };
  const jobs = /^actions\/runs\/(\d+)\/jobs\?filter=latest&per_page=100&page=1$/.exec(path);
  return jobs ? { body: jobsPage(listed.find(l => l.run.id === Number(jobs[1]))?.jobs ?? []) } : discovery(setup)(path);
};
const ci = (name: string, jobs: unknown[], extra: Record<string, unknown> = {}, id = 1) => ({ run: run(id, name, extra), jobs });

afterEach(() => vi.unstubAllGlobals());

describe("the repository's CI on one exact commit", () => {
  it('is green when every run finished with every job done, skipped and neutral jobs as no fault, and asks only for the Actions runs of the exact commit with the repository token', async () => {
    const called = github(actions([ci('CI', [job(11, 1, 'test (1)'), job(12, 1, 'test (2)'), job(13, 1, 'publish', { conclusion: 'skipped' }), job(14, 1, 'lint', { conclusion: 'neutral' })])]));
    expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 2 });
    expect(called.map(c => c.path)).toEqual([
      RUNS_AT_COMMIT, 'actions/workflows/ci.yml', 'actions/runs/1/jobs?filter=latest&per_page=100&page=1',
    ]);
    expect(called[0]!.init).toMatchObject({ method: 'GET', redirect: 'manual', headers: expect.objectContaining({ authorization: `Bearer ${REPO.token}` }) as unknown });
  });

  it('counts the jobs of every run: two workflows that both finished are green together', async () => {
    github(actions([ci('CI', [job(11, 1, 'test')], {}, 1), ci('Images', [job(21, 2, 'build'), job(22, 2, 'scan')], {}, 2)]));
    expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 3 });
  });

  describe('what only a workflow run proves (B1)', () => {
    it('is not green on a success status or a success check run of another app, which anyone with write access can post: no Actions run is on the commit', async () => {
      const called = github(path => path === RUNS_AT_COMMIT ? { body: runsPage([]) } : path === `contents/.github/workflows?ref=${COMMIT}` ? { body: [{ type: 'file', name: 'ci.yml' }] } : path.startsWith(`commits/${COMMIT}/status`)
        ? { body: { sha: COMMIT, state: 'success', total_count: 1, statuses: [{ context: 'ci/forged', state: 'success' }] } }
        : path.startsWith(`commits/${COMMIT}/check-runs`) ? { body: { total_count: 1, check_runs: [{ name: 'forged', head_sha: COMMIT, status: 'completed', conclusion: 'success', app: { slug: 'evil' } }] } } : undefined);
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'absent' });
      expect(called.map(c => c.path).filter(p => p.startsWith(`commits/${COMMIT}`))).toEqual([]);
    });

    it('does not count a run from a fork as proof for the commit', async () => {
      github(path => path === RUNS_AT_COMMIT
        ? { body: runsPage([run(7, 'CI', { head_repository: { full_name: 'fork/shop' } })]) }
        : path === `contents/.github/workflows?ref=${COMMIT}` ? { body: [{ type: 'file', name: 'ci.yml' }] } : undefined);
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'absent' });
    });

    it('compares the repository without case, as GitHub names it', async () => {
      github(actions([ci('CI', [job(11, 1, 'test')], { repository: { full_name: 'ACME/Shop' }, head_repository: { full_name: 'Acme/shop' } })]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 1 });
    });
  });

  describe('CI that is reported in part (B2)', () => {
    it('is pending while one of two workflows is still under way, though the other finished green', async () => {
      github(actions([ci('CI', [job(11, 1, 'test')], {}, 1), ci('Images', [], { status: 'in_progress', conclusion: null }, 2)]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'pending', check: 'Images', url: 'https://github.com/acme/shop/actions/runs/2', outcome: 'in_progress' });
    });

    it('is pending while a job of a finished run has not finished', async () => {
      github(actions([ci('CI', [job(11, 1, 'test (1)'), job(12, 1, 'test (2)', { status: 'in_progress', conclusion: null })])]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'pending', check: 'CI / test (2)', url: 'https://github.com/acme/shop/actions/runs/1/job/12', outcome: 'in_progress' });
    });

    it('is pending, never green, for a run that finished with no job listed: a job is missing', async () => {
      github(actions([ci('CI', [])]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'pending', check: 'CI', url: 'https://github.com/acme/shop/actions/runs/1', outcome: 'no job of it has reported' });
    });

    it('is unread when the jobs listed are fewer than its total says: a job is missing from the list', async () => {
      github(path => path === RUNS_AT_COMMIT ? { body: runsPage([run(1, 'CI')]) } : path.includes('/jobs') ? { body: jobsPage(path.endsWith('page=1') ? [job(11, 1, 'test')] : [], 3) } : discovery()(path));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('has run nothing that succeeded where every job was skipped or neutral, or every run was skipped', async () => {
      github(actions([ci('CI', [job(11, 1, 'publish', { conclusion: 'skipped' }), job(12, 1, 'lint', { conclusion: 'neutral' })])]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'idle', checks: 2 });
      github(actions([ci('CI', [], { conclusion: 'skipped' })]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'idle', checks: 1 });
    });

    it('does not let a skipped workflow count for a success next to nothing that succeeded', async () => {
      github(actions([ci('CI', [], { conclusion: 'skipped' }, 1), ci('Images', [], { conclusion: 'neutral' }, 2)]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'idle' });
    });
  });

  it('is red on the first run that failed, with its name and link, though another is still under way', async () => {
    github(actions([ci('CI', [], { status: 'in_progress', conclusion: null }, 1), ci('Images', [], { conclusion: 'failure', html_url: 'https://github.com/acme/shop/actions/runs/9' }, 2)]));
    expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'red', check: 'Images', url: 'https://github.com/acme/shop/actions/runs/9', outcome: 'failure' });
  });

  it.each(['cancelled', 'timed_out', 'action_required', 'stale', 'startup_failure'])('is red on a run that ended %s', async conclusion => {
    github(actions([ci('CI', [job(11, 1, 'test')], {}, 1), ci('images', [], { conclusion }, 2)]));
    expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', check: 'images', outcome: conclusion });
  });

  it('is red on a job that failed in a run that says success, named with its workflow', async () => {
    github(actions([ci('CI', [job(11, 1, 'test (1)'), job(12, 1, 'test (2)', { conclusion: 'failure' })])]));
    expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'red', check: 'CI / test (2)', url: 'https://github.com/acme/shop/actions/runs/1/job/12', outcome: 'failure' });
  });

  it.each(['queued', 'in_progress', 'waiting', 'requested', 'pending'])('is pending on a run that is %s, and reads no job of it', async state => {
    const called = github(actions([ci('CI', [job(11, 1, 'test')], { status: state, conclusion: null })]));
    expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'pending', check: 'CI', outcome: state });
    expect(called.map(c => c.path)).not.toContain('actions/runs/1/jobs?filter=latest&per_page=100&page=1');
  });

  it('puts first a failure over a pending run', async () => {
    github(actions([ci('a', [], { status: 'queued', conclusion: null }, 1), ci('b', [], { conclusion: 'failure' }, 2)]));
    expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', check: 'b' });
  });

  describe('tests that were skipped prove nothing (B1)', () => {
    it("is red, never green, for Images' run where the first job saw a status that says the tests passed and so skipped them: mark and images succeeded, test did not run", async () => {
      github(actions([ci('Images', [job(11, 1, 'mark'), job(12, 1, 'test', { conclusion: 'skipped' }), job(13, 1, 'images (hornhoof)')])]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'red', check: 'Images / test', url: 'https://github.com/acme/shop/actions/runs/1/job/12', outcome: 'skipped' });
    });

    it.each(['test', 'Test', 'tests', 'test (1)', 'test (3/4)', 'tests (linux, 22)'])('is red for a skipped test job named %s', async name => {
      github(actions([ci('CI', [job(11, 1, 'mark'), job(12, 1, name, { conclusion: 'skipped' })])]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', outcome: 'skipped' });
    });

    it('is red for a skipped test job whatever else passed, and names it first before one that is still pending', async () => {
      github(actions([ci('CI', [job(11, 1, 'lint', { status: 'in_progress', conclusion: null }), job(12, 1, 'test (2)', { conclusion: 'skipped' }), job(13, 1, 'build')])]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', check: 'CI / test (2)', outcome: 'skipped' });
    });

    it.each(['test-real', 'passed', 'contest', 'latest', 'publish', 'e2e tests', 'test_real'])('does not take a skipped job named %s for a skipped test job', async name => {
      github(actions([ci('CI', [job(11, 1, 'test'), job(12, 1, name, { conclusion: 'skipped' })])]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 1 });
    });
  });

  describe('only the release workflow counts (B5)', () => {
    it('is absent, not green, where the one run on the commit is another workflow\'s: anyone with write access can start Media on a branch', async () => {
      github(actions([ci('Media', [job(51, 5, 'build')], { workflow_id: 9 }, 5)]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'absent' });
    });

    it('goes on the release workflow alone: another workflow\'s failed or unfinished run on the commit is no proof and no blocker', async () => {
      github(actions([
        ci('CI', [job(11, 1, 'test')], {}, 1),
        ci('Media', [], { workflow_id: 9, conclusion: 'failure' }, 5),
        ci('Docs', [], { workflow_id: 8, status: 'in_progress', conclusion: null }, 6),
      ]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 1 });
    });

    it('reads no job of another workflow\'s run', async () => {
      const called = github(actions([ci('CI', [job(11, 1, 'test')], {}, 1), ci('Media', [job(51, 5, 'build')], { workflow_id: 9 }, 5)]));
      await githubCiReader()(REPO, COMMIT);
      expect(called.map(c => c.path).filter(p => p.includes('/jobs'))).toEqual(['actions/runs/1/jobs?filter=latest&per_page=100&page=1']);
    });
  });

  describe("the release workflow is the one the repository settings name (B6, B7)", () => {
    const images = wf(1, 'Images');
    const site = wf(2, 'Installer site');
    const imagesRun = ci('Images', [job(11, 1, 'mark'), job(12, 1, 'test (1)'), job(13, 1, 'images')], {}, 1);
    const named = { ...REPO, releaseWorkflow: images.path };

    it('is the workflow named by its path, whatever other workflows the repository has or ran', async () => {
      const called = github(actions([imagesRun, ci('Installer site', [job(21, 2, 'deploy')], { workflow_id: 2 }, 2)], { workflows: [images, site] }));
      expect(await githubCiReader()(named, COMMIT)).toEqual({ state: 'green', checks: 3 });
      expect(called.map(c => c.path)).toEqual([RUNS_AT_COMMIT, 'actions/workflows/images.yml', 'actions/runs/1/jobs?filter=latest&per_page=100&page=1']);
    });

    it('does not take the other workflow for the release: its run alone is absent, and its failure blocks nothing', async () => {
      github(actions([ci('Installer site', [job(21, 2, 'deploy')], { workflow_id: 2 }, 2)], { workflows: [images, site] }));
      expect(await githubCiReader()(named, COMMIT)).toEqual({ state: 'absent' });
      github(actions([imagesRun, ci('Installer site', [], { workflow_id: 2, conclusion: 'failure' }, 2)], { workflows: [images, site] }));
      expect(await githubCiReader()(named, COMMIT)).toEqual({ state: 'green', checks: 3 });
    });

    it.each([undefined, null, ''])('is unnamed, and says to name it in the repository settings, where the settings name none (%j), with no run on the commit or one', async releaseWorkflow => {
      const none = { ...REPO, releaseWorkflow };
      github(actions([imagesRun], { workflows: [images, site] }));
      expect(await githubCiReader()(none, COMMIT)).toEqual({ state: 'unnamed', why: 'name the release workflow in the repository settings.' });
      github(path => path === RUNS_AT_COMMIT ? { body: runsPage([]) } : path === `contents/.github/workflows?ref=${COMMIT}` ? { body: [{ type: 'file', name: 'images.yml' }] } : undefined);
      expect(await githubCiReader()(none, COMMIT)).toEqual({ state: 'unnamed', why: 'name the release workflow in the repository settings.' });
    });

    it('is unnamed where the path the settings name is no active workflow of the repository', async () => {
      github(actions([imagesRun], { workflows: [images, wf(3, 'Old', { state: 'disabled_manually' })] }));
      for (const path of ['.github/workflows/old.yml', '.github/workflows/gone.yml', 'images.yml', '.github/workflows/IMAGES.yml']) {
        expect(await githubCiReader()({ ...REPO, releaseWorkflow: path }, COMMIT)).toMatchObject({ state: 'unnamed', why: expect.stringContaining('not an active workflow') as unknown });
      }
    });

    it("never reads the repository's releases or tags to tell it: a version release any token can publish (B7) chooses nothing", async () => {
      const called = github(path => /^releases|^git\/ref|^git\/tags/.test(path)
        ? { body: [{ tag_name: 'v0.43.1', draft: false, prerelease: false, published_at: '2026-11-24T13:00:00Z' }] }
        : actions([ci('Media', [job(51, 5, 'build')], { workflow_id: 9 }, 5)], { workflows: [images, wf(9, 'Media')] })(path));
      expect(await githubCiReader()(named, COMMIT)).toEqual({ state: 'absent' });
      expect(called.map(c => c.path).filter(p => /release|tag|contents/.test(p))).toEqual([]);
    });

    it('is unread, never green, where the workflow named cannot be read', async () => {
      github(path => path === 'actions/workflows/images.yml' ? { status: 502 } : actions([imagesRun])(path));
      expect(await githubCiReader()(named, COMMIT)).toMatchObject({ state: 'unread' });
      github(path => path === 'actions/workflows/images.yml' ? { body: { not: 'a workflow' } } : actions([imagesRun])(path));
      expect(await githubCiReader()(named, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('asks for the workflow it names by its file name alone, so a repository with any number of workflows is read', async () => {
      const many = Array.from({ length: 80 }, (_v, i) => wf(100 + i, `W${i}`));
      const called = github(actions([imagesRun], { workflows: [images, ...many] }));
      expect(await githubCiReader()(named, COMMIT)).toMatchObject({ state: 'green' });
      expect(called.filter(c => c.path.startsWith('actions/workflows'))).toHaveLength(1);
    });
  });

  describe('only a full run counts, never one a mark or an earlier commit narrowed (B1)', () => {
    const jobs = [job(11, 1, 'mark'), job(12, 1, 'test (1)'), job(13, 1, 'images')];
    const jobsOf8 = [job(21, 8, 'mark'), job(22, 8, 'test (1)'), job(23, 8, 'images')];

    it.each([
      ['a run on a push, whose title a commit message can write', { event: 'push', display_title: 'Images (full run)' }],
      ['a run of a pull request, whose title its author writes', { event: 'pull_request', display_title: 'fix (full run)' }],
      ['a run by hand without the input full', { display_title: 'Images' }],
      ['a run by hand that says full only in its middle', { display_title: 'Images (full run) of nothing' }],
      ['a run by hand with no title', { display_title: null }],
    ])('is absent for %s: it narrowed or proves nothing, so a full run must be started', async (_what, extra) => {
      github(actions([ci('Images', jobs, extra)]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'absent' });
    });

    it('leaves a narrowed run neither to prove nor to block, beside a full one', async () => {
      github(actions([ci('Images', [], { event: 'pull_request', display_title: 'Images', conclusion: 'failure' }, 7), ci('Images', jobsOf8, {}, 8)]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 3 });
    });

    it('is red where the full run failed, and pending while it goes on', async () => {
      github(actions([ci('Images', [], { conclusion: 'failure' })]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', outcome: 'failure' });
      github(actions([ci('Images', [], { status: 'in_progress', conclusion: null })]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'pending', outcome: 'in_progress' });
    });
  });

  describe('a commit no workflow run is on', () => {
    const WORKFLOWS = [{ type: 'file', name: 'images.yml' }];
    const UNCONFIGURED = { ...REPO, releaseWorkflow: null };
    const RUNS_AT_DEFAULT = `actions/runs?head_sha=${DEFAULT}&per_page=100&page=1`;
    const REGISTERED = 'actions/workflows?per_page=1';
    const CHECKS_AT_DEFAULT = `commits/${DEFAULT}/check-runs?filter=latest&per_page=1`;
    const STATUS_AT_DEFAULT = `commits/${DEFAULT}/status?per_page=100`;
    const CHECKS_AT_COMMIT = `commits/${COMMIT}/check-runs?filter=latest&per_page=1`;
    const STATUS_AT_COMMIT = `commits/${COMMIT}/status?per_page=100`;
    const COMMIT_TREE = 'd'.repeat(40);
    const DEFAULT_TREE = 'e'.repeat(40);
    const ROOTS = { [COMMIT]: COMMIT_TREE, [DEFAULT]: DEFAULT_TREE };
    const LEGACY_STATUS = { context: 'hornhoof/tests', state: 'success' };
    const tree = (sha: string, entries: unknown[] = [], truncated = false) => ({ body: { sha, tree: entries, truncated } });
    /* A repository whose default branch head is DEFAULT, with what is given at that head; the commit has no run, and keeps the
       workflow files given for it (none where undefined). */
    const repository = (own: Answer | undefined, head: { workflows?: Answer; list?: Answer; info?: Answer } = {}) => (path: string): Answer | undefined => {
      if (path === RUNS_AT_COMMIT || path === RUNS_AT_DEFAULT) return { body: runsPage([]) };
      if (path === '') return head.info ?? { body: { default_branch: 'main' } };
      if (path === 'commits?per_page=1') return head.list ?? { body: [{ sha: DEFAULT }] };
      if (path === `contents/.github/workflows?ref=${COMMIT}`) return own;
      if (path === `contents/.github/workflows?ref=${DEFAULT}`) return head.workflows;
      if (path === REGISTERED) return { body: { total_count: 0, workflows: [] } };
      if (path === CHECKS_AT_DEFAULT || path === CHECKS_AT_COMMIT) return { body: { total_count: 0, check_runs: [] } };
      if (path === STATUS_AT_DEFAULT) return { body: { sha: DEFAULT, total_count: 0, statuses: [] } };
      if (path === STATUS_AT_COMMIT) return { body: { sha: COMMIT, total_count: 0, statuses: [] } };
      for (const [commit, root] of Object.entries(ROOTS)) {
        if (path === `git/commits/${commit}`) return { body: { sha: commit, tree: { sha: root } } };
        if (path === `git/trees/${root}`) return tree(root);
      }
      return undefined;
    };

    it('is absent where the commit keeps workflow files that have not run on it yet, and asks nothing of the default branch', async () => {
      const called = github(repository({ body: WORKFLOWS }));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'absent' });
      expect(called.map(c => c.path)).toEqual([RUNS_AT_COMMIT, `contents/.github/workflows?ref=${COMMIT}`]);
    });

    it('has no CI when neither the commit nor the default branch keeps a workflow file, and no check or status ever reported on the default branch', async () => {
      const called = github(repository(undefined));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'none' });
      expect(called.map(c => c.path)).toEqual([
        RUNS_AT_COMMIT, `contents/.github/workflows?ref=${COMMIT}`, `git/commits/${COMMIT}`, `git/trees/${COMMIT_TREE}`, '', 'commits?per_page=1',
        `contents/.github/workflows?ref=${DEFAULT}`, `git/commits/${DEFAULT}`, `git/trees/${DEFAULT_TREE}`,
        RUNS_AT_DEFAULT, REGISTERED, CHECKS_AT_DEFAULT, STATUS_AT_DEFAULT, CHECKS_AT_COMMIT, STATUS_AT_COMMIT,
      ]);
    });

    it('has no CI where the workflow folders hold no workflow', async () => {
      const files = { body: [{ type: 'file', name: 'README.md' }, { type: 'dir', name: 'actions.yml' }] };
      github(repository(files, { workflows: files }));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'none' });
    });

    it('has no CI when the only historical status is the Hornhoof test mark and there is no evidence of Actions', async () => {
      github(path => {
        if (path === STATUS_AT_DEFAULT) return { body: { sha: DEFAULT, total_count: 1, statuses: [LEGACY_STATUS] } };
        if (path === STATUS_AT_COMMIT) return { body: { sha: COMMIT, total_count: 1, statuses: [LEGACY_STATUS] } };
        return repository(undefined)(path);
      });
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'none' });
    });

    it.each([
      [RUNS_AT_COMMIT, COMMIT, 'unnamed'],
      [RUNS_AT_DEFAULT, DEFAULT, 'stripped'],
    ])('keeps a fork-head run of this repository as Actions evidence at %s', async (at, commit, state) => {
      github(path => path === at
        ? { body: runsPage([run(1, 'CI', { head_sha: commit, head_repository: { full_name: 'fork/shop' } })]) }
        : repository(undefined)(path));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state });
    });

    it.each([COMMIT, DEFAULT])('does not accept an unconfirmed workflow directory 404 at %s', async commit => {
      github(path => path === `git/commits/${commit}` ? { status: 404 } : repository(undefined)(path));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('accepts absence when the tree of .github contains no workflows', async () => {
      const dir = 'b'.repeat(40);
      const called = github(path => {
        if (path === `git/trees/${COMMIT_TREE}`) return tree(COMMIT_TREE, [{ path: '.github', type: 'tree', sha: dir }]);
        if (path === `git/trees/${dir}`) return tree(dir, [{ path: 'CODEOWNERS', type: 'blob', sha: 'f'.repeat(40) }]);
        return repository(undefined)(path);
      });
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'none' });
      expect(called.some(call => call.path === `git/trees/${dir}`)).toBe(true);
    });

    it('is unread when the exact tree shows a workflow directory that could not be read', async () => {
      const dir = 'b'.repeat(40);
      github(path => {
        if (path === `git/trees/${COMMIT_TREE}`) return tree(COMMIT_TREE, [{ path: '.github', type: 'tree', sha: dir }]);
        if (path === `git/trees/${dir}`) return tree(dir, [{ path: 'workflows', type: 'tree', sha: 'f'.repeat(40) }]);
        return repository(undefined)(path);
      });
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('is stripped, never none, for a commit that deleted every workflow file where the default branch keeps them', async () => {
      github(repository(undefined, { workflows: { body: WORKFLOWS } }));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toEqual({ state: 'stripped', branch: 'main' });
    });

    it('is stripped when the configured release workflow has no file on the commit', async () => {
      github(repository(undefined));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'stripped', branch: 'main' });
    });

    it.each<[string, string, unknown]>([
      ['an Actions run on the default branch', RUNS_AT_DEFAULT, runsPage([run(1, 'CI', { head_sha: DEFAULT, event: 'push' })])],
      ['a registered disabled workflow', REGISTERED, { total_count: 2, workflows: [wf(1, 'CI', { state: 'disabled_manually' })] }],
      ['a check run on the default branch', CHECKS_AT_DEFAULT, { total_count: 1, check_runs: [{ head_sha: DEFAULT }] }],
      ['another status on the default branch', STATUS_AT_DEFAULT, { sha: DEFAULT, total_count: 1, statuses: [{ context: 'ci/test' }] }],
      ['more statuses beyond the Hornhoof mark', STATUS_AT_DEFAULT, { sha: DEFAULT, total_count: 2, statuses: [LEGACY_STATUS, { context: 'ci/jenkins' }] }],
      ['a workflow file kept as a symlink on the default branch', `contents/.github/workflows?ref=${DEFAULT}`, [{ type: 'symlink', name: 'ci.yml' }]],
    ])('is stripped with no workflow file on either commit when GitHub reports %s', async (_what, at, body) => {
      github(path => path === at ? { body } : repository(undefined)(path));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toEqual({ state: 'stripped', branch: 'main' });
    });

    it.each<[string, string, unknown]>([
      ['a check run', CHECKS_AT_COMMIT, { total_count: 1, check_runs: [{ head_sha: COMMIT }] }],
      ['a workflow file kept as a symlink', `contents/.github/workflows?ref=${COMMIT}`, [{ type: 'symlink', name: 'ci.yaml' }]],
      ['a workflow file listed as a submodule entry', `contents/.github/workflows?ref=${COMMIT}`, [{ type: 'submodule', name: 'ci.yml' }]],
      ['another status', STATUS_AT_COMMIT, { sha: COMMIT, total_count: 1, statuses: [{ context: 'ci/test' }] }],
    ])('requires a named workflow if the release candidate has %s and the default branch is clear', async (_what, at, body) => {
      github(path => path === at ? { body } : repository(undefined)(path));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'unnamed' });
    });

    it.each([
      ['a server error on the default branch', { list: { status: 500 } }],
      ['a repository with no commits', { list: { status: 409, body: { message: 'Git Repository is empty.' } } }],
      ['an empty list of commits', { list: { body: [] } }],
      ['a default branch head that is no commit id', { list: { body: [{ sha: 'main' }] } }],
      ['a repository that names no default branch', { info: { body: {} } }],
      ['workflow files of the default branch that cannot be read', { workflows: { status: 500 } }],
    ])('is unread, never none, for %s', async (_what, head) => {
      github(repository(undefined, head));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('is unread when the workflow folder of the commit cannot be read', async () => {
      github(repository({ status: 500 }));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it.each<[string, string, Answer]>([
      ['inaccessible default branch runs', RUNS_AT_DEFAULT, { status: 403 }],
      ['default branch runs for another commit', RUNS_AT_DEFAULT, { body: runsPage([run(1, 'CI')]) }],
      ['default branch runs for another repository and commit', RUNS_AT_DEFAULT, { body: runsPage([run(1, 'CI', { repository: { full_name: 'another/shop' } })]) }],
      ['runs for another repository on the candidate', RUNS_AT_COMMIT, { body: runsPage([run(1, 'CI', { repository: { full_name: 'another/shop' } })]) }],
      ['a fork-head run for another SHA on the candidate', RUNS_AT_COMMIT, { body: runsPage([run(1, 'CI', { head_sha: DEFAULT, head_repository: { full_name: 'fork/shop' } })]) }],
      ['an incomplete default branch run list', RUNS_AT_DEFAULT, { body: runsPage([], 1) }],
      ['inaccessible registered workflows', REGISTERED, { status: 404 }],
      ['an incomplete registered workflow list', REGISTERED, { body: { total_count: 1, workflows: [] } }],
      ['an inconsistent empty registered workflow list', REGISTERED, { body: { total_count: 0, workflows: [wf(1, 'CI')] } }],
      ['inaccessible statuses', STATUS_AT_DEFAULT, { status: 502 }],
      ['malformed check runs', CHECKS_AT_DEFAULT, { body: { total_count: 'many' } }],
      ['an incomplete check run list', CHECKS_AT_DEFAULT, { body: { total_count: 1, check_runs: [] } }],
      ['a check run from another commit', CHECKS_AT_DEFAULT, { body: { total_count: 1, check_runs: [{ head_sha: COMMIT }] } }],
      ['statuses from another commit', STATUS_AT_DEFAULT, { body: { sha: COMMIT, total_count: 1, statuses: [LEGACY_STATUS] } }],
      ['an incomplete status list', STATUS_AT_DEFAULT, { body: { sha: DEFAULT, total_count: 1, statuses: [] } }],
      ['an inconsistent empty status list', STATUS_AT_DEFAULT, { body: { sha: DEFAULT, total_count: 0, statuses: [LEGACY_STATUS] } }],
      ['a status list shorter than its total', STATUS_AT_DEFAULT, { body: { sha: DEFAULT, total_count: 3, statuses: [LEGACY_STATUS, { context: 'ci/jenkins' }] } }],
      ['an empty workflow folder listing, which no Git tree holds', `contents/.github/workflows?ref=${COMMIT}`, { body: [] }],
      ['an empty workflow folder listing on the default branch', `contents/.github/workflows?ref=${DEFAULT}`, { body: [] }],
      ['the commit lookup returning a different SHA', `git/commits/${COMMIT}`, { body: { sha: DEFAULT, tree: { sha: COMMIT_TREE } } }],
      ['a truncated Git tree', `git/trees/${COMMIT_TREE}`, tree(COMMIT_TREE, [], true)],
      ['a Git tree for a different SHA', `git/trees/${DEFAULT_TREE}`, tree(COMMIT_TREE)],
      ['a workflow folder listing at the GitHub truncation limit', `contents/.github/workflows?ref=${COMMIT}`, { body: Array.from({ length: 1_000 }, (_, i) => ({ type: 'file', name: `${i}.txt` })) }],
    ])('is unread for %s', async (_what, at, answer) => {
      github(path => path === at ? answer : repository(undefined)(path));
      expect(await githubCiReader()(UNCONFIGURED, COMMIT)).toMatchObject({ state: 'unread' });
    });
  });

  describe('an address the reader cannot place as github.com (B3)', () => {
    it.each([
      'https://git.example.test/acme/shop.git',
      'https://github.com.evil.test/acme/shop',
      'https://gitlab.com/acme/shop',
      'http://github.com/acme/shop',
      'https://user:pw@github.com/acme/shop',
      'https://github.com/acme',
      'git@github.com:acme/shop.git',
      'not an address',
      '',
    ])('is unsupported, never no CI, and asks nobody: %s', async url => {
      const called = github(() => ({ status: 500 }));
      expect(await githubCiReader()({ url, token: 'x' }, COMMIT)).toMatchObject({ state: 'unsupported' });
      expect(called).toEqual([]);
    });
  });

  it('reads no commit that is not a full commit id', async () => {
    const called = github(() => ({ status: 500 }));
    expect(await githubCiReader()(REPO, 'main')).toMatchObject({ state: 'unread' });
    expect(called).toEqual([]);
  });

  describe('what GitHub answers that cannot be trusted', () => {
    it.each([
      ['a server error', () => ({ status: 502 })],
      ['a repository it cannot see', () => ({ status: 404 })],
      ['an answer that is no list of runs', () => ({ body: { total_count: 'many' } })],
      ['a run of another commit', () => ({ body: runsPage([run(1, 'CI', { head_sha: 'd'.repeat(40) })]) })],
      ['a list shorter than its total', () => ({ body: runsPage([run(1, 'CI')], 2) })],
      ['more runs than one page', () => ({ body: runsPage([run(1, 'CI')], 101) })],
    ])('is unread for %s', async (_what, answer) => {
      github(path => (path === RUNS_AT_COMMIT ? answer() : undefined));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it.each([
      ['a job of another run', { run_id: 99 }],
      ['a job of another commit', { head_sha: 'd'.repeat(40) }],
      ['a job of another attempt', { run_attempt: 2 }],
    ])('is unread for %s', async (_what, extra) => {
      github(actions([ci('CI', [job(11, 1, 'test', extra)])]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('is unread when GitHub does not answer in time', async () => {
      vi.stubGlobal('fetch', async () => { throw new DOMException('timed out', 'TimeoutError'); });
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'unread', why: "GitHub didn't answer while its checks were read" });
    });
  });

  describe('a long list of jobs', () => {
    const page = (from: number, count: number, total: number) => jobsPage(Array.from({ length: count }, (_v, i) => job(from + i, 1, `test (${from + i})`)), total);
    const runs = (path: string): Answer | undefined => (path === RUNS_AT_COMMIT ? { body: runsPage([run(1, 'CI')]) } : discovery()(path));

    it('is read page by page until every job is in', async () => {
      const called = github(path => {
        if (path.includes('/jobs') && path.endsWith('page=1')) return { body: page(1, 100, 150) };
        if (path.includes('/jobs') && path.endsWith('page=2')) return { body: page(101, 50, 150) };
        return runs(path);
      });
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'green', checks: 150 });
      expect(called.filter(c => c.path.includes('/jobs')).map(c => c.path.slice(-6))).toEqual(['page=1', 'page=2']);
    });

    it('is unread when a page comes back empty or the total changes under it', async () => {
      github(path => (path.includes('/jobs') ? { body: path.endsWith('page=1') ? page(1, 100, 150) : page(101, 0, 150) } : runs(path)));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
      github(path => (path.includes('/jobs') ? { body: path.endsWith('page=1') ? page(1, 100, 150) : page(101, 50, 151) } : runs(path)));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it('is unread for a run with more jobs than the pages it reads', async () => {
      github(path => (path.includes('/jobs') ? { body: page(1, 100, 5000) } : runs(path)));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'unread', why: 'it has more jobs than are read' });
    });
  });

  describe("GitHub's request limit", () => {
    const limited = { status: 403, body: { message: 'API rate limit exceeded' }, headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': String(RESET_UNIX) } };

    it('says so, and when it ends, rather than guessing what CI says', async () => {
      github(() => limited);
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'limited', limit: { remaining: 0, resetAt: RESET_UNIX * 1000 } });
    });

    it('is not mistaken for a refusal of 403 with requests left', async () => {
      github(() => ({ status: 403, headers: { 'x-ratelimit-remaining': '12' } }));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'unread' });
    });

    it("is kept for the account, so the server's other readers stop asking once one met it, and no request goes out", async () => {
      const warned: unknown[] = [];
      const limits = new GitHubLimits(() => Date.UTC(2026, 10, 24, 14, 0), limit => warned.push(limit));
      const called = github(() => limited);
      const read = githubCiReader(limits);
      expect(await read(REPO, COMMIT)).toMatchObject({ state: 'limited' });
      const before = called.length;
      expect(await read(REPO, COMMIT)).toMatchObject({ state: 'limited', limit: { resetAt: RESET_UNIX * 1000 } });
      expect(called).toHaveLength(before);
      expect(warned).toHaveLength(1);
    });
  });

  describe('what GitHub names that an agent will read', () => {
    it('keeps a name to one short line and a link to a plain https address', async () => {
      github(actions([ci('x'.repeat(400), [], { conclusion: 'failure', html_url: 'javascript:alert(1)' }, 1), ci('y', [], { conclusion: 'failure', html_url: 'http://github.com/a' }, 2)]));
      const red = await githubCiReader()(REPO, COMMIT);
      expect(red).toMatchObject({ state: 'red', url: null });
      expect(red.state === 'red' && red.check).toHaveLength(160);
      github(actions([ci('line one\nline two', [], { conclusion: 'failure', html_url: `https://user:pw@github.com/a` })]));
      expect(await githubCiReader()(REPO, COMMIT)).toEqual({ state: 'red', check: 'line one line two', url: null, outcome: 'failure' });
    });

    it('names a run with no name by its path', async () => {
      github(actions([ci('', [], { name: null, path: '.github/workflows/ci.yml', conclusion: 'failure' })]));
      expect(await githubCiReader()(REPO, COMMIT)).toMatchObject({ state: 'red', check: '.github/workflows/ci.yml' });
    });
  });
});
