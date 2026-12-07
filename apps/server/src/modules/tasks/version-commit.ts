import type { Ctx } from '../../app.js';
import type { RepoAddress } from '../testruns/refs.js';

/* The version commit of a patch release, as the release script and the release notes make it: it moves nothing but our own
   versions to the patch's, in the package files that keep them, and adds the notes of that release to CHANGELOG.md. */

type Reader = Partial<Pick<Ctx, 'readCompare' | 'readRepoFile'>>;
type Commit = { sha: string; parents: string[] };
type Texts = [before: string, after: string];

/* The check the choice of tests and the image builds use for the versions a release moves, which the server image carries. */
type OwnVersions = { isOwnManifest(path: string, workspaces: string[]): boolean; withoutVersions(path: string, text: string): string };
const ownVersions = (): Promise<OwnVersions> => import(/* @vite-ignore */ new URL('../../../../../scripts/release/workspace-versions.mjs', import.meta.url).href) as Promise<OwnVersions>;

const CHANGELOG = 'CHANGELOG.md';
const LOCK = 'package-lock.json';

async function textAt(ctx: Reader, repo: RepoAddress, path: string, commit: string): Promise<string | null> {
  const read = await ctx.readRepoFile?.(repo, path, commit, 10_000);
  return read && 'text' in read ? read.text : null;
}

/* The workspace patterns of the root package.json, none where it can't be read. */
function workspacesOf(text: string | null): string[] {
  try {
    const listed = (JSON.parse(text ?? '') as { workspaces?: unknown }).workspaces;
    return Array.isArray(listed) ? listed.filter((pattern): pattern is string => typeof pattern === 'string') : [];
  } catch {
    return [];
  }
}

type Versioned = { version?: unknown; packages?: Record<string, Versioned> };

/* Our own versions a package file keeps: its own, and in the lockfile those of the root and the workspaces, the only
   entries outside node_modules. */
function ownVersionsIn(path: string, data: Versioned): unknown[] {
  if (path !== LOCK) return [data.version];
  const own = Object.entries(data.packages ?? {}).filter(([key]) => !key.split('/').includes('node_modules'));
  return [data.version, ...own.map(([, entry]) => entry.version)];
}

/* Nothing but our own versions changed in the package file, and each of them is the patch's. */
function movesVersions(own: OwnVersions, path: string, [before, after]: Texts, version: string): boolean {
  try {
    return own.withoutVersions(path, before) === own.withoutVersions(path, after)
      && ownVersionsIn(path, JSON.parse(after) as Versioned).every(found => found === version);
  } catch {
    return false;
  }
}

/* The notes of exactly this release added, as one section with its heading, and nothing else of the changelog changed. */
function addsNotes([before, after]: Texts, version: string): boolean {
  const start = after.indexOf(`\n## [${version}]`) + 1;
  if (!start || before.includes(`\n## [${version}]`)) return false;
  const next = after.indexOf('\n## ', start);
  return after.slice(0, start) + (next < 0 ? '' : after.slice(next + 1)) === before;
}

/* What the commit changes, from its one parent: none for a merge, a first commit or a change that could not be read whole. */
async function changedBy(ctx: Reader, repo: RepoAddress, commit: Commit): Promise<{ parent: string; paths: string[] } | null> {
  const [parent, other] = commit.parents;
  if (!parent || other) return null;
  const compared = await ctx.readCompare?.(repo, { base: parent, head: commit.sha }, 10_000);
  return compared?.complete && compared.paths.length ? { parent, paths: compared.paths } : null;
}

/* Whether commit is the version commit of the patch version: every file it changes is a package file of ours or the
   changelog, changed only as a release moves them. Anything that could not be read is no version commit. */
export async function isVersionCommit(ctx: Reader, repo: RepoAddress, commit: Commit, version: string): Promise<boolean> {
  const changed = await changedBy(ctx, repo, commit);
  if (!changed) return false;
  const workspaces = workspacesOf(await textAt(ctx, repo, 'package.json', changed.parent));
  const own = await ownVersions();
  for (const path of changed.paths) {
    if (path !== CHANGELOG && !own.isOwnManifest(path, workspaces)) return false;
    const before = await textAt(ctx, repo, path, changed.parent), after = await textAt(ctx, repo, path, commit.sha);
    if (before === null || after === null) return false;
    if (!(path === CHANGELOG ? addsNotes([before, after], version) : movesVersions(own, path, [before, after], version))) return false;
  }
  return true;
}
