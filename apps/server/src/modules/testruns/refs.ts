import { COMMIT_SHA, ownBranch } from '@hornhoof/protocol';

/* How long a repository may take to say where its branches are. */
const READ_MS = 30_000;
/* The most of a repository's answer the server reads: hundreds of thousands of refs. */
export const REFS_MAX_BYTES = 32 * 1024 * 1024;
const ADVERTISEMENT = 'application/x-git-upload-pack-advertisement';
const HEADS = 'refs/heads/';

export type RepoAddress = { url: string; token: string };
/* A branch or tag by name, or the branch of a task. */
export type CommitWanted = { branch: string } | { task: number };
export type CommitAt = { branch: string; commitSha: string } | { problem: string };
export type CommitReader = (repo: RepoAddress, want: CommitWanted, timeoutMs?: number) => Promise<CommitAt>;

/* The refs in git's smart HTTP answer: lines that start with their length in bytes, in four hex digits, each an object
   name and a ref, the first with what the server can do after a NUL. A flush has a length and no line. */
function advertisedRefs(body: Buffer): Map<string, string> {
  const refs = new Map<string, string>();
  let at = 0;
  while (at + 4 <= body.length) {
    const size = Number.parseInt(body.toString('latin1', at, at + 4), 16);
    if (Number.isNaN(size)) break;
    if (size > 4) {
      const [sha, ref] = body.toString('utf8', at + 4, at + size).split('\0')[0]!.trimEnd().split(' ');
      if (ref && COMMIT_SHA.test(sha!)) refs.set(ref, sha!);
    }
    at += Math.max(size, 4);
  }
  return refs;
}

/* What git clone --branch would take: the branch, else the tag, and for an annotated tag the commit it points at. */
function commitIn(refs: Map<string, string>, want: CommitWanted): CommitAt {
  const names = () => [...refs.keys()].filter(ref => ref.startsWith(HEADS)).map(ref => ref.slice(HEADS.length));
  const found = 'branch' in want ? want : ownBranch(names(), want.task);
  if ('problem' in found) return found;
  const { branch } = found;
  const commitSha = refs.get(`${HEADS}${branch}`) ?? refs.get(`refs/tags/${branch}^{}`) ?? refs.get(`refs/tags/${branch}`);
  return commitSha ? { branch, commitSha } : { problem: `The repository has no branch ${branch}. Push it, or name the branch to test.` };
}

function refsAddress(url: string): URL {
  const at = new URL(url);
  at.pathname = `${at.pathname.replace(/\/+$/, '')}/info/refs`;
  at.search = '?service=git-upload-pack';
  return at;
}

/* The token goes as git sends it from a node. fetch drops it when a redirect leaves the repository's host. */
const headersFor = (token: string): Record<string, string> => ({
  accept: ADVERTISEMENT,
  'user-agent': 'git/hornhoof',
  ...(token ? { authorization: `Basic ${Buffer.from(`x-access-token:${token}`).toString('base64')}` } : {}),
});

/* An answer up to REFS_MAX_BYTES, read no further than that. */
async function within(res: Response): Promise<Buffer | null> {
  const chunks: Uint8Array[] = [];
  let size = 0;
  for await (const chunk of res.body ?? []) {
    size += chunk.length;
    if (size > REFS_MAX_BYTES) return null;
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

/* The commit a repository's branch is at now, asked of the repository itself. Git's own protocol over HTTP, as the
   server's image has no git. It says what went wrong rather than throw, and never with the token. timeUp: when the time
   is up, the real clock's unless a test drives its own. */
export const readCommit = async (repo: RepoAddress, want: CommitWanted, timeoutMs = READ_MS, timeUp = (ms: number) => AbortSignal.timeout(ms)): Promise<CommitAt> => {
  const cannot = (why: string) => ({ problem: `Hornhoof could not read the branches of ${repo.url}: ${why}.` });
  const signal = timeUp(timeoutMs);
  try {
    const res = await fetch(refsAddress(repo.url), { headers: headersFor(repo.token), signal });
    if (!res.ok) return cannot(`it answered ${res.status}`);
    if (!res.headers.get('content-type')?.startsWith(ADVERTISEMENT)) return cannot('the address is not a git repository');
    const body = await within(res);
    return body ? commitIn(advertisedRefs(body), want) : cannot('its answer is too long');
  } catch {
    return cannot(signal.aborted ? `it did not answer within ${timeoutMs} ms` : 'it could not be reached');
  }
};
