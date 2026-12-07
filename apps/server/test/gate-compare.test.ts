import { afterEach, describe, expect, it, vi } from 'vitest';
import { githubReaders, heldLineage, readCompare, readMerged, readTree, treePaths } from '../src/modules/testruns/compare.js';
import { exactComparison } from '../src/modules/tasks/review-context.js';
import { branchHolds } from '../src/modules/tasks/turn-integration.js';
import { GitHubLimits, repoScopeOf, withRepoCompany } from '../src/modules/testruns/github-limit.js';

const sha = 'a'.repeat(40);
const fixture = (files: { filename: string; previous_filename?: string; patch?: string; additions: number; deletions: number }[] = [{ filename: 'src/view.ts', patch: '+const title = "Saved";', additions: 1, deletions: 0 }]) => ({ base_commit: { sha: 'b'.repeat(40) }, commits: [{ sha }], total_commits: 1, status: 'ahead', files });
const repo = { url: 'https://github.com/acme/shop.git', token: 'fixture-token-never-output' };
afterEach(() => vi.unstubAllGlobals());

describe('a text file of a commit', () => {
  const { readRepoFile } = githubReaders();

  it('reads it as the commit keeps it, without following redirects', async () => {
    const fetcher = vi.fn().mockResolvedValue(new Response('{"version":"1.7.1"}'));
    vi.stubGlobal('fetch', fetcher);
    expect(await readRepoFile(repo, 'apps/web/package.json', sha)).toEqual({ text: '{"version":"1.7.1"}' });
    expect(fetcher.mock.calls[0]![0]).toBe(`https://api.github.com/repos/acme/shop/contents/apps/web/package.json?ref=${sha}`);
    expect(fetcher.mock.calls[0]![1]).toMatchObject({ redirect: 'manual', headers: { accept: 'application/vnd.github.raw+json' } });
  });

  it('asks nothing for a name that is no full commit id', async () => {
    const fetcher = vi.fn();
    vi.stubGlobal('fetch', fetcher);
    expect(await readRepoFile(repo, 'package.json', 'main')).toEqual({ problem: 'The commit is not a full commit id.' });
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('reads nothing of another host', async () => {
    const fetcher = vi.fn();
    vi.stubGlobal('fetch', fetcher);
    expect(await readRepoFile({ ...repo, url: 'https://gitlab.com/acme/shop' }, 'package.json', sha)).toEqual({ problem: 'Only a repository on github.com can be read.' });
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('names the file GitHub did not give, with nothing of its answer', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(`no ${repo.token}`, { status: 404 })));
    expect(await readRepoFile(repo, 'package.json', sha)).toEqual({ problem: `GitHub didn't give package.json of ${sha}.` });
  });

  it('says that GitHub refuses for its rate limit', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{}', { status: 403, headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': '2000000000' } })));
    expect(await readRepoFile(repo, 'package.json', sha)).toEqual({ problem: expect.stringMatching(/limit/i) as unknown });
  });
});

describe('trusted repository comparison', () => {
  it('reads actual changed paths and patches, pinned to the returned commits, without following redirects', async () => {
    const fetcher = vi.fn().mockResolvedValue(new Response(JSON.stringify(fixture())));
    vi.stubGlobal('fetch', fetcher);
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: true, baseSha: 'b'.repeat(40), headSha: sha, paths: ['src/view.ts'], diff: '+const title = "Saved";' });
    expect(fetcher.mock.calls[0][0]).toBe('https://api.github.com/repos/acme/shop/compare/main...turn-8?per_page=250');
    expect(fetcher.mock.calls[0][1]).toMatchObject({ redirect: 'manual', headers: { authorization: `Bearer ${repo.token}` } });
  });

  it.each(['https://gitlab.com/acme/shop', 'https://github.com.evil.test/acme/shop', 'https://user:password@github.com/acme/shop', 'not a URL'])('fails closed without requesting unsupported address %s', async url => {
    const fetcher = vi.fn();
    vi.stubGlobal('fetch', fetcher);
    expect(await readCompare({ ...repo, url }, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: false });
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('includes both names of a renamed sensitive path', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify(fixture([{ filename: 'ordinary.ts', previous_filename: 'auth/session.ts', patch: '+x', additions: 1, deletions: 0 }])))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: true, paths: ['ordinary.ts', 'auth/session.ts'] });
  });

  it('names a file GitHub shows no patch of, a binary or a large one, instead of taking the comparison for unknown', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify(fixture([{ filename: 'binary.png', additions: 0, deletions: 0 }])))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: true, paths: ['binary.png'], diff: 'GitHub shows no patch of binary.png: 0 lines added, 0 removed.', omitted: [{ path: 'binary.png', additions: 0, deletions: 0 }] });
  });

  it.each([{}, { files: [{ filename: 'a.ts', patch: '+cut', additions: 10, deletions: 0 }] }, { files: Array.from({ length: 300 }, (_, i) => ({ filename: `${i}.ts`, patch: '+x', additions: 1, deletions: 0 })) }])('treats malformed, truncated or capped patches as incomplete', async change => {
    const body = Object.keys(change).length ? { ...fixture(), ...change } : {};
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify(body))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: false });
  });

  it('never reads a file list GitHub capped at 300 as clean, yet proves by its status and commits that the head holds the base', async () => {
    const files = Array.from({ length: 300 }, (_, i) => ({ filename: `src/${i}.ts`, patch: '+x', additions: 1, deletions: 0 }));
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify(fixture(files)))));
    const read = await readCompare(repo, { base: 'main', head: 'turn-8' });
    expect(read).toEqual({ complete: false, reason: 'too-many-files', lineage: { baseSha: 'b'.repeat(40), headSha: sha, commits: [{ sha, parents: [] }] } });
    expect(exactComparison(read, 'b'.repeat(40), sha)).toBe(false);
    expect(heldLineage(read, 'b'.repeat(40), sha)).toEqual({ baseSha: 'b'.repeat(40), headSha: sha, commits: [{ sha, parents: [] }] });
    /* The commits it proves are those of the two named commits, never of others. */
    expect(heldLineage(read, sha, sha)).toBeNull();
    expect(heldLineage(read, 'b'.repeat(40), 'c'.repeat(40))).toBeNull();
  });

  it('reads every commit of a long comparison whose files GitHub capped, and proves nothing where the commits are short', async () => {
    const files = Array.from({ length: 300 }, (_, i) => ({ filename: `src/${i}.ts`, patch: '+x', additions: 1, deletions: 0 }));
    const page1 = Array.from({ length: 250 }, () => ({ sha: '1'.repeat(40), parents: [{ sha: 'b'.repeat(40) }] }));
    vi.stubGlobal('fetch', vi.fn(async (url: string) => new Response(JSON.stringify(url.endsWith('&page=2')
      ? { commits: [{ sha, parents: [{ sha: '1'.repeat(40) }] }], total_commits: 251 }
      : { ...fixture(files), commits: page1, total_commits: 251 }))));
    const read = await readCompare(repo, { base: 'main', head: 'turn-8' });
    expect(read).toMatchObject({ complete: false, reason: 'too-many-files', lineage: { baseSha: 'b'.repeat(40), headSha: sha } });
    expect(!read.complete && read.lineage?.commits?.length).toBe(251);
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ ...fixture(files), commits: page1, total_commits: 251 }))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'incomplete-comparison' });
  });

  it('proves the line of a comparison whose patch GitHub cut short, but takes none of its files', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify(fixture([{ filename: 'a.ts', patch: '+cut', additions: 10, deletions: 0 }])))));
    const read = await readCompare(repo, { base: 'main', head: 'turn-8' });
    expect(read).toEqual({ complete: false, reason: 'incomplete-comparison', lineage: { baseSha: 'b'.repeat(40), headSha: sha, commits: [{ sha, parents: [] }] } });
    expect('paths' in read).toBe(false);
  });

  it.each(['behind', 'diverged'])('proves no line for a %s comparison with a capped file list', async status => {
    const files = Array.from({ length: 300 }, (_, i) => ({ filename: `src/${i}.ts`, patch: '+x', additions: 1, deletions: 0 }));
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ ...fixture(files), status }))));
    const read = await readCompare(repo, { base: 'main', head: 'turn-8' });
    expect(read).toEqual({ complete: false, reason: 'not-an-ancestor' });
    expect(heldLineage(read, 'b'.repeat(40), sha)).toBeNull();
  });

  it('pins an identical comparison and fails closed when a non-identical result names no head commit', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ ...fixture(), commits: [], total_commits: 0, status: 'identical', files: [] }))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: true, baseSha: 'b'.repeat(40), headSha: 'b'.repeat(40), paths: [], diff: '', omitted: [], commits: [] });
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ ...fixture(), commits: [], files: [] }))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'incomplete-comparison' });
  });

  it('reads every commit of a long comparison page by page, with its parents, and takes the head from the last page', async () => {
    const [first, second, third] = ['1', '2', '3'].map(c => c.repeat(40));
    const page1 = Array.from({ length: 250 }, () => ({ sha: first, parents: [{ sha: 'b'.repeat(40) }] }));
    const fetcher = vi.fn(async (url: string) => new Response(JSON.stringify(url.endsWith('&page=2')
      ? { commits: [{ sha: second, parents: [{ sha: first }] }, { sha: third, parents: [{ sha: second }] }], total_commits: 252 }
      : { ...fixture(), commits: page1, total_commits: 252 })));
    vi.stubGlobal('fetch', fetcher);
    const read = await readCompare(repo, { base: 'main', head: 'turn-8' });
    expect(read).toMatchObject({ complete: true, headSha: third, paths: ['src/view.ts'] });
    expect(read.complete && read.commits!.slice(-3)).toEqual([{ sha: first, parents: ['b'.repeat(40)] }, { sha: second, parents: [first] }, { sha: third, parents: [second] }]);
    expect(read.complete && read.commits!.length).toBe(252);
    expect(fetcher.mock.calls.map(([url]) => url)).toEqual(['', '&page=2'].map(page => `https://api.github.com/repos/acme/shop/compare/main...turn-8?per_page=250${page}`));
  });

  it('does not claim head provenance from a commit inventory it cannot read whole', async () => {
    const page = Array.from({ length: 250 }, () => ({ sha }));
    /* A short first page that counts more, a later page that lists nothing, or another count than the first, leaves the
       inventory short. */
    const short = vi.fn(async () => new Response(JSON.stringify({ ...fixture(), total_commits: 251 })));
    vi.stubGlobal('fetch', short);
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'incomplete-comparison' });
    expect(short).toHaveBeenCalledTimes(1);
    for (const later of [{ commits: [], total_commits: 251 }, { commits: [{ sha: '2'.repeat(40) }], total_commits: 252 }]) {
      vi.stubGlobal('fetch', vi.fn(async (url: string) => new Response(JSON.stringify(url.includes('&page=') ? later : { ...fixture(), commits: page, total_commits: 251 }))));
      expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'incomplete-comparison' });
    }
    /* Past 20 pages of 250 the comparison is too long to read. */
    const full = { commits: page, total_commits: 5001 };
    const fetcher = vi.fn(async (url: string) => new Response(JSON.stringify(url.includes('&page=') ? full : { ...fixture(), commits: page, total_commits: 5001 })));
    vi.stubGlobal('fetch', fetcher);
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'incomplete-comparison' });
    expect(fetcher).toHaveBeenCalledTimes(20);
  });

  it.each(['behind', 'diverged'])('does not certify ancestor inclusion for %s source', async status => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ ...fixture(), status }))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toMatchObject({ complete: false });
  });

  it('handles timeout, HTTP error, redirect and private error text without leaking credentials or failing submit', async () => {
    for (const status of [302, 401, 403, 404, 500]) {
      vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(repo.token, { status })));
      const result = await readCompare(repo, { base: 'main', head: 'turn-8' });
      expect(result).toMatchObject({ complete: false });
      expect(JSON.stringify(result)).not.toContain(repo.token);
    }
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error(repo.token)));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' })).toEqual({ complete: false, reason: 'compare-unavailable' });
    vi.stubGlobal('fetch', (_url: string, options: RequestInit) => new Promise((_resolve, reject) => options.signal!.addEventListener('abort', () => reject(new Error('timeout')))));
    expect(await readCompare(repo, { base: 'main', head: 'turn-8' }, 5)).toEqual({ complete: false, reason: 'compare-unavailable' });
  });
});

/* GitHub's answer, read no further than 32 MiB: past that it is too large, whatever follows. The body is made as it is pulled
   and counts what was pulled; an endless answer would otherwise fill the server's memory. */
const CAP = 32 * 1024 * 1024;
function endless(head: string): { response: Response; pulled: () => number } {
  const space = new Uint8Array(1024 * 1024).fill(0x20);
  let pulled = 0;
  const body = new ReadableStream<Uint8Array>({
    start(controller) { controller.enqueue(new TextEncoder().encode(head)); },
    pull(controller) {
      if (pulled > CAP * 2) { controller.enqueue(new TextEncoder().encode('}')); controller.close(); return; }
      pulled += space.length;
      controller.enqueue(space);
    },
  });
  return { response: new Response(body), pulled: () => pulled };
}

describe('a GitHub answer past its size', () => {
  it('stops reading at 32 MiB: the comparison and the tree are too large, and whether a branch is in main is unknown', async () => {
    const cases = [
      { head: '{"status":"behind","ahead_by":0,"behind_by":3', read: () => readMerged(repo, { base: 'main', head: sha }), want: null },
      { head: JSON.stringify(fixture()).slice(0, -1), read: () => readCompare(repo, { base: 'main', head: 'turn-8' }), want: { complete: false, reason: 'compare-too-large' } },
      { head: '{"truncated":false,"tree":[]', read: () => readTree(repo, sha), want: { complete: false, reason: 'tree-too-large' } },
    ];
    for (const { head, read, want } of cases) {
      const answer = endless(head);
      vi.stubGlobal('fetch', vi.fn().mockResolvedValue(answer.response));
      expect(await read()).toEqual(want);
      expect(answer.pulled()).toBeLessThanOrEqual(CAP + 4 * 1024 * 1024);
    }
  });
});

describe("a commit's files with what each holds", () => {
  it('names the mode, kind and content of every file and submodule, and only where GitHub names them all', () => {
    const tree = [{ path: 'apps', type: 'tree', mode: '040000', sha: '1'.repeat(40) }, { path: 'apps/a.ts', type: 'blob', mode: '100644', sha: '2'.repeat(40) }, { path: 'vendor/lib', type: 'commit', mode: '160000', sha: '3'.repeat(40) }];
    expect(treePaths({ truncated: false, tree })).toEqual({ complete: true, paths: ['apps/a.ts'],
      entries: [{ path: 'apps/a.ts', type: 'blob', mode: '100644', sha: '2'.repeat(40) }, { path: 'vendor/lib', type: 'commit', mode: '160000', sha: '3'.repeat(40) }] });
    expect(treePaths({ truncated: false, tree: [{ path: 'apps/a.ts', type: 'blob' }] })).toEqual({ complete: true, paths: ['apps/a.ts'] });
    expect(treePaths({ truncated: true, tree })).toEqual({ complete: false, reason: 'incomplete-tree' });
  });
});

describe('a branch holds a commit, however many files lie between them', () => {
  const at = { url: 'https://github.com/acme/shop.git', branch: 'main', token: '' };
  const capped = (base: string, head: string) => ({ complete: false as const, reason: 'too-many-files', lineage: { baseSha: base, headSha: head, commits: [] } });
  it.each([403, 429])('reports the GitHub limit and its UTC reset on HTTP %s', async status => {
    const reset = Date.UTC(2030, 0, 1, 23, 45) / 1000;
    vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status, headers: {
      'x-ratelimit-remaining': '0',
      'x-ratelimit-reset': String(reset),
    } })));
    await expect(branchHolds({ readMerged, readCompare }, at, 'e'.repeat(40), sha))
      .rejects.toThrow('request limit is used up until 23:45 UTC');
  });

  it('takes the line of a capped comparison where GitHub could not say by status, and nothing else', async () => {
    const head = 'c'.repeat(40);
    expect(await branchHolds({ readMerged: async () => null, readCompare: async (_repo, refs) => capped(refs.base, refs.head) }, at, head, sha)).toBe(true);
    await expect(branchHolds({ readMerged: async () => null, readCompare: async () => capped(sha, 'd'.repeat(40)) }, at, head, sha))
      .rejects.toThrow("GitHub didn't answer with the commit history");
    expect(await branchHolds({ readMerged: async () => null, readCompare: async () => ({ complete: false, reason: 'not-an-ancestor' }) }, at, head, sha)).toBe(false);
  });

  it('checks Git before REST and only reuses a positive proof for the same repository, credential and exact SHAs', async () => {
    const git = vi.fn().mockResolvedValueOnce(true).mockResolvedValue(false);
    const rest = vi.fn();
    const ctx = { readGitAncestry: git, readMerged: rest };
    const head = 'e'.repeat(40);
    expect(await branchHolds(ctx, at, head, sha)).toBe(true);
    expect(await branchHolds(ctx, at, head, sha)).toBe(true);
    expect(git).toHaveBeenCalledTimes(1);
    expect(git).toHaveBeenCalledWith(at, head, sha, expect.any(Number));
    expect(await branchHolds(ctx, { ...at, token: 'different-fixture-token' }, head, sha)).toBe(false);
    expect(await branchHolds(ctx, at, 'f'.repeat(40), sha)).toBe(false);
    expect(git).toHaveBeenCalledTimes(3);
    expect(rest).not.toHaveBeenCalled();
  });

  it('shares the same limit between merge status, full comparison and branch ancestry until the reset', async () => {
    const resetAt = Date.UTC(2030, 0, 1, 23, 45);
    let now = resetAt - 60_000;
    const warned = vi.fn(), changed = vi.fn();
    const githubLimits = new GitHubLimits(() => now, warned, changed);
    const fetcher = vi.fn()
      .mockResolvedValueOnce(new Response(null, { status: 403, headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': String(resetAt / 1000) } }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ status: 'behind' })));
    vi.stubGlobal('fetch', fetcher);
    const ctx = githubReaders(githubLimits);
    const scoped = withRepoCompany({ ...at }, 'co-a');
    const head = 'e'.repeat(40);
    await expect(ctx.readMerged(scoped, { base: 'main', head: sha })).rejects.toThrow('23:45 UTC');
    expect(githubLimits.cards([scoped])).toEqual([]);
    await expect(ctx.readCompare(scoped, { base: sha, head })).resolves.toMatchObject({ complete: false, reason: 'github-rate-limit', rateLimit: { resetAt } });
    await expect(branchHolds(ctx, scoped, head, sha)).rejects.toThrow('23:45 UTC');
    await expect(ctx.readMerged(withRepoCompany({ ...at, url: 'https://github.com/acme/another.git' }, 'co-a'), { base: 'main', head: sha })).rejects.toThrow('23:45 UTC');
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(warned).toHaveBeenCalledExactlyOnceWith({ remaining: 0, resetAt });
    expect(changed).toHaveBeenCalledTimes(1);
    expect(githubLimits.hasCards()).toBe(true);
    expect(githubLimits.cards([scoped])).toEqual([{ repository: 'acme/shop', resetAt }]);
    now = resetAt;
    githubLimits.expire();
    expect(githubLimits.hasCards()).toBe(false);
    expect(githubLimits.cards([scoped])).toEqual([]);
    expect(changed).toHaveBeenCalledTimes(2);
    expect(await branchHolds(ctx, scoped, head, sha)).toBe(true);
    expect(fetcher).toHaveBeenCalledTimes(2);
  });

  it('scopes repeated cards by repository address and token and keeps the later reset time', () => {
    const earlier = Date.UTC(2030, 0, 1, 22, 0);
    const later = Date.UTC(2030, 0, 1, 23, 30);
    const now = earlier - 60_000;
    const githubLimits = new GitHubLimits(() => now, () => {});
    const tokenA = { url: 'https://github.com/acme/shop.git', token: 'token-a' };
    const tokenB = { url: 'https://github.com/acme/shop.git', token: 'token-b' };
    const tokenC = { url: 'https://github.com/acme/shop.git', token: 'token-c' };
    const nonGithub = { url: 'https://gitlab.com/acme/shop.git', token: 'token-a' };
    for (const [repo, resetAt] of [[tokenA, null], [tokenA, null], [tokenB, later], [tokenB, later], [tokenC, earlier], [tokenC, earlier]] as const) {
      githubLimits.refused(repo, { remaining: 0, resetAt });
    }
    expect(githubLimits.cards([nonGithub, { url: tokenA.url, token: 'wrong-token' }])).toEqual([]);
    expect(githubLimits.cards([tokenA, nonGithub])).toEqual([{ repository: 'acme/shop', resetAt: null }]);
    expect(githubLimits.cards([tokenA, tokenB, tokenC])).toEqual([{ repository: 'acme/shop', resetAt: later }]);
    expect(githubLimits.cards([tokenB, tokenA])).toEqual([{ repository: 'acme/shop', resetAt: later }]);
  });

  it('caches negative proofs for exact 40-hex SHAs and never caches mutable ref names', async () => {
    const git = vi.fn().mockResolvedValue(false);
    const rest = vi.fn().mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    const ctx = { readGitAncestry: git, readMerged: rest };
    const head = 'e'.repeat(40);
    expect(await branchHolds(ctx, at, head, sha)).toBe(false);
    expect(await branchHolds(ctx, at, head, sha)).toBe(false);
    expect(git).toHaveBeenCalledTimes(1);
    expect(await branchHolds(ctx, at, 'main', sha)).toBe(true);
    expect(await branchHolds(ctx, at, 'main', sha)).toBe(false);
    expect(rest).toHaveBeenCalledTimes(2);
  });

  it('does not leak cards for unattributed tokenless public repositories while keeping backoff active', async () => {
    const resetAt = Date.UTC(2030, 0, 1, 23, 45);
    const now = resetAt - 60_000;
    const githubLimits = new GitHubLimits(() => now, () => {});
    const anon = { url: 'https://github.com/acme/public.git', token: '' };
    githubLimits.refused(anon, { remaining: 0, resetAt });
    githubLimits.refused(anon, { remaining: 0, resetAt });
    expect(githubLimits.cards([anon])).toEqual([]);
    const read = vi.fn();
    await expect(githubLimits.request(anon, read)).rejects.toThrow('23:45 UTC');
    expect(read).not.toHaveBeenCalled();
  });

  it('isolates company-attributed public and shared-token cards and fails closed on corrupt tokens', () => {
    const resetAt = Date.UTC(2030, 0, 1, 23, 45);
    const now = resetAt - 60_000;
    const githubLimits = new GitHubLimits(() => now, () => {});
    const pubA = withRepoCompany({ url: 'https://github.com/acme/public.git', token: '' }, 'co-a');
    const pubB = withRepoCompany({ url: 'https://github.com/acme/public.git', token: '' }, 'co-b');
    githubLimits.refused(pubA, { remaining: 0, resetAt });
    githubLimits.refused(pubA, { remaining: 0, resetAt });
    expect(githubLimits.cards([pubA])).toEqual([{ repository: 'acme/public', resetAt }]);
    expect(githubLimits.cards([pubB])).toEqual([]);
    expect(repoScopeOf({ url: null, tokenEnc: null }, 'co-a', () => 'unused')).toBeNull();
    expect(repoScopeOf({ url: pubA.url, tokenEnc: null }, 'co-a', () => 'unused')).toEqual({ url: pubA.url, token: '', companyId: 'co-a' });
    expect(repoScopeOf({ url: pubA.url, tokenEnc: 'enc' }, 'co-a', () => { throw new Error('bad'); })).toBeNull();
  });
});
