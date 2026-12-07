import { execFile } from 'node:child_process';
import { realpathSync, type Dirent } from 'node:fs';
import { lstat, readdir, readFile, readlink, rm } from 'node:fs/promises';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import type { TaskStates } from '@hornhoof/protocol';
import { isRootUser, type JobUser } from './isolation.js';
import { GitPreparationError, realGit, type Git } from './workspace.js';

type Owner = { user: JobUser | null; home: string | null };
export type Tree = { path: string; branch: string | null; locked: boolean; prunable: boolean };

/* The branch of a task's work or release check as Hornhoof names it: task-<n> or release-check-<n>. */
const TASK_BRANCH = /^(?:task|release-check)-(\d+)(?:-|$)/;

/* git's own list of the clone's worktrees, the clone itself first. */
export function treesOf(listed: string): Tree[] {
  return listed.split('\0\0').map(record => record.split('\0').filter(Boolean)).filter(fields => fields[0]?.startsWith('worktree ')).map(fields => ({
    path: fields[0]!.slice('worktree '.length),
    branch: fields.find(f => f.startsWith('branch refs/heads/'))?.slice('branch refs/heads/'.length) ?? null,
    locked: fields.some(f => f === 'locked' || f.startsWith('locked ')),
    prunable: fields.some(f => f === 'prunable' || f.startsWith('prunable ')),
  }));
}

/* A folder a copy of a task's work is made in by habit: wt-<n> or work-<n>. */
const TASK_FOLDER = /^(?:wt|work)-(\d+)$/;

function taskOfFolder(folderName: string, cloneBase = ''): number {
  const byBranch = TASK_BRANCH.exec(folderName) ?? TASK_FOLDER.exec(folderName);
  if (byBranch) return Number(byBranch[1]);
  if (cloneBase && folderName.startsWith(`${cloneBase}-`)) {
    const tail = folderName.slice(cloneBase.length + 1);
    if (/^\d+$/.test(tail)) return Number(tail);
  }
  return 0;
}

/* A branch of another name, <word>-<n>, which says a task only where its folder names the same; never a turn's or a release's. */
const OTHER_BRANCH = /^([a-z][a-z0-9]*)-(\d+)$/;
const NO_TASK = new Set(['turn', 'release', 'main', 'master', 'hotfix']);

/* Which task a worktree or clone is on, or 0 when it is on none (such as main or a turn branch). A detached worktree
   falls back to its folder name when named task-<n>, release-check-<n>, wt-<n>, work-<n> or <clone>-<n>. A branch of
   another name, such as design-<n>, counts when that folder name gives the same number. */
export function taskOfTree(tree: Tree, cloneBase = ''): number {
  const byFolder = taskOfFolder(basename(tree.path), cloneBase);
  if (!tree.branch) return byFolder;
  const match = TASK_BRANCH.exec(tree.branch);
  if (match) return Number(match[1]);
  const other = OTHER_BRANCH.exec(tree.branch);
  return other && !NO_TASK.has(other[1]!) && Number(other[2]) === byFolder ? byFolder : 0;
}

const real = (path: string): string | null => {
  try {
    return realpathSync(path);
  } catch {
    return null;
  }
};

const why = (err: unknown) => (err instanceof GitPreparationError ? err.outcome.stderr : err instanceof Error ? err.message : String(err)).split('\n').map(l => l.trim()).find(Boolean) ?? 'no reason was given';

/* What git ignores in a copy that comes back by itself: installed dependencies, builds, caches and test output, a folder or
   a file of that name at any depth, or a file ending so. A closed task's worktree goes only when all it ignores is of these;
   anything else git ignores is on no remote, so the worktree stays for a person to see. */
export const REBUILDABLE = ['node_modules', 'dist', 'build', '.cache', 'coverage', '.next', '.nuxt', '.turbo', '.parcel-cache', '.vite', '__pycache__', '.pytest_cache', '.mypy_cache', '.ruff_cache', '.venv', 'target', '.gradle', 'test-results', 'playwright-report', 'blob-report', 'e2e/results', '.eslintcache', '.DS_Store', '*.tsbuildinfo'] as const;

/* Whether a path git lists as ignored, a folder with its slash, is of what comes back by itself. */
export function rebuildable(entry: string): boolean {
  const path = `/${entry.replace(/\/$/, '')}`;
  return REBUILDABLE.some(name => (name.startsWith('*.') ? path.endsWith(name.slice(1)) : path.endsWith(`/${name}`) || path.includes(`/${name}/`)));
}

/* The reports the author check writes again in a .metrics folder at any depth. Only these go with a copy: anything else in
   such a folder is on no remote, and keeps the copy. */
const REPORTS = new Set(['crap.edn', 'dry.edn']);
const isReports = (entry: string) => /(^|\/)\.metrics\/$/.test(entry);

/* What a .metrics folder git ignores holds besides those reports, by its path in the copy, as git lists it running as the
   agent: the node, maybe root, never walks the folder itself, which the agent could have made a link to elsewhere since
   git named it (#2332). git follows no link, and names what is behind none. */
async function otherThanReports(run: CloneRun, path: string, entry: string): Promise<string[]> {
  const files = (await run(['--literal-pathspecs', 'ls-files', '-z', '--others', '--ignored', '--exclude-standard', '--', entry], path)).split('\0').filter(Boolean);
  return files.filter(file => !(`${dirname(file)}/` === entry && REPORTS.has(basename(file))));
}

/* What git ignores in a worktree, from ls-files with --directory: a folder ignored whole is one entry, and git also lists
   the folders not in the repository that hold what it ignores, which are left out here as their entries stand for them. */
function ownIgnored(listed: string): string[] {
  const entries = listed.split('\0').filter(Boolean);
  return entries.filter(entry => !(entry.endsWith('/') && entries.some(other => other !== entry && other.startsWith(entry))));
}

const named = (paths: string[]) => (paths.length > 5 ? `${paths.slice(0, 5).join(', ')} and ${paths.length - 5} more` : paths.join(', '));

/* Why a closed task's worktree stays. */
export type KeptWhy = 'locked' | 'uncommitted' | 'unpushed' | 'ignored' | 'failed';
export type ClosedCopy = { path: string; task: number } & ({ removed: true } | { removed: false; why: KeptWhy; reason: string; ignored?: string[] });
export type CloneRun = (args: string[], cwd: string) => Promise<string>;

/* git in the agent's folder as the agent's user, never as root: git reads settings of the agent's own that can run
   programs. Null where it would run as root. reach: how a turn's git reaches its repository's host, so its remote can be
   asked. No file system monitor of the repository's settings answers for it: one that
   says nothing changed would hide the agent's changes from the look that lets a folder go. */
export function agentGit(agentDir: string, owner: Owner, git: Git = realGit, reach: Record<string, string> = {}): CloneRun | null {
  if (!owner.user && isRootUser()) return null;
  const env = {
    ...reach,
    PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin',
    HOME: owner.home ?? process.env.HOME ?? agentDir,
    GIT_TERMINAL_PROMPT: '0',
    GIT_CONFIG_COUNT: '1',
    GIT_CONFIG_KEY_0: 'core.fsmonitor',
    GIT_CONFIG_VALUE_0: 'false',
  };
  return (args, cwd) => git(args, { cwd, env, user: owner.user });
}

const notPushed = (ahead: string) =>
  ahead === '1' ? '1 commit of it is not on the remote' : /^\d+$/.test(ahead) ? `${ahead} commits of it are not on the remote` : 'git could not tell whether its commits are on the remote';

export type StayReason = { why: KeptWhy; reason: string; ignored?: string[] };

/* Whether the remote is asked: the folder of the copy that goes, which the remote must lie outside of, as all in it goes
   with the copy; false where only the clone's own record of its remote is looked at. */
type Asking = string | false;

/* Why a finished task's worktree must stay now, or null if everything in it is on a remote or rebuildable. A file git does
   not know counts as a change, whatever the agent's own git settings say of showing such files. Each submodule in it, at
   any depth, is looked at the same way and with all its refs: what it holds is on its own remote or nowhere, which the
   worktree's status and commits do not show. remote: the remote itself is asked last whether it has the commits, which the
   clone's own record of the remote's branches does not prove. */
export async function keepReason(run: CloneRun, path: string, allRefs = false, remote: Asking = false): Promise<StayReason | null> {
  const own = await confirmedReason(run, path, allRefs, remote);
  if (own) return own;
  const submodules = (await run(['submodule', 'foreach', '--quiet', '--recursive', 'pwd'], path)).split('\n').map(line => line.trim()).filter(Boolean);
  for (const submodule of submodules) {
    const stay = await confirmedReason(run, submodule, true, remote);
    if (!stay) continue;
    const at = relative(path, submodule) || submodule;
    return { ...stay, reason: `in its submodule ${at}, ${stay.reason}`, ...(stay.ignored ? { ignored: stay.ignored.map(entry => `${at}/${entry}`) } : {}) };
  }
  return asideReason(run, path, submodules);
}

/* How many entries the look through git's repositories of submodules goes through before it gives up. */
const MODULES_LOOK_MAX = 10_000;

/* The repositories git keeps of a repository's submodules, at any depth of its modules folder, a submodule's own among
   them: a folder with a HEAD, a file or, as git writes it with core.preferSymlinkRefs, a link (#2333). What is in one is
   not looked through but its own modules. Links are not followed. Null when
   the folder could not be looked through whole. */
async function keptModules(modules: string): Promise<string[] | null> {
  const found: string[] = [], waiting = [modules];
  let seen = 0;
  while (waiting.length) {
    const dir = waiting.pop()!;
    const entries = await readdir(dir, { withFileTypes: true }).catch(() => null);
    if (!entries || (seen += entries.length) > MODULES_LOOK_MAX) return null;
    const { repo, next } = moduleFolder(dir, entries);
    if (repo) found.push(dir);
    waiting.push(...next);
  }
  return found;
}

/* One folder in git's modules folder: whether it is a repository, and the folders under it to look through then, of a
   repository only its own modules. */
function moduleFolder(dir: string, entries: Dirent[]): { repo: boolean; next: string[] } {
  const repo = entries.some(entry => entry.name === 'HEAD' && (entry.isFile() || entry.isSymbolicLink()));
  return { repo, next: entries.filter(entry => entry.isDirectory() && (!repo || entry.name === 'modules')).map(entry => join(dir, entry.name)) };
}

/* Why a repository stays for a submodule's repository git keeps of it that no checked-out submodule is of: one taken out by
   deinit, removed from the repository, or of another branch keeps its commits there, where foreach does not go and nothing
   here can tell what the remote has of them (#2332). submodules: the checked-out ones, at any depth. */
async function asideReason(run: CloneRun, path: string, submodules: string[]): Promise<StayReason | null> {
  const modules = (await run(['rev-parse', '--path-format=absolute', '--git-path', 'modules'], path)).trim();
  const at = await lstat(modules).catch(() => null);
  if (!at) return null;
  const kept = at.isDirectory() ? await keptModules(modules) : null;
  if (!kept) return { why: 'failed', reason: "git's folder of its submodules' repositories could not be looked through" };
  const used = await checkedOutModules(run, submodules);
  const aside = kept.find(dir => !used.has(realOr(dir)));
  return aside === undefined ? null : { why: 'unpushed', reason: `git keeps ${keptName(modules, aside)}, which is not checked out, and what of it is on no remote cannot be told` };
}

/* A kept repository as a reason names it, by where it really is: by no name where the look reached it through a link the
   agent put in since, as it may be of another's folder. */
function keptName(modules: string, dir: string): string {
  const home = real(modules), at = real(dir);
  return home && at?.startsWith(home + sep) ? `the repository of its submodule ${relative(home, at)}` : 'a repository of a submodule';
}

const realOr = (path: string): string => real(path) ?? path;

/* The repositories git keeps of the checked-out submodules, by their real paths. */
async function checkedOutModules(run: CloneRun, submodules: string[]): Promise<Set<string>> {
  const used = new Set<string>();
  for (const submodule of submodules) used.add(realOr((await run(['rev-parse', '--absolute-git-dir'], submodule)).trim()));
  return used;
}

/* One repository's own reason, and then, where the remote is to be asked, its own remote's word on its commits: a
   submodule's and a nested repository's too, as the clone's record of any remote does not prove what it has. */
const confirmedReason = async (run: CloneRun, path: string, allRefs: boolean, remote: Asking): Promise<StayReason | null> =>
  (await ownKeepReason(run, path, allRefs, remote)) ?? (remote ? remoteReason(run, path, allRefs, remote) : null);

/* The fetch that brings what the clone lacks of the remote's branches: into its record of them alone, whatever the clone's
   own settings say. Those could map the remote's branches onto the clone's own, or prune them, and so take away the very
   commits the remote does not have before the count that would keep the copy for them (#2332). */
const FETCH_REMOTE = ['fetch', '--quiet', '--no-tags', '--no-write-fetch-head', '--no-prune', '--recurse-submodules=no', '--refmap=', 'origin', '+refs/heads/*:refs/remotes/origin/*'];

/* Whether the remote has its commits now, as the remote itself says: a branch the remote deleted stays in the clone's own
   record of it. What the clone lacks of the remote's branches it fetches once, before it judges. A remote that cannot be
   asked keeps the copy, and one in the copy itself, which goes with it. */
async function remoteReason(run: CloneRun, path: string, allRefs: boolean, copy: string): Promise<StayReason | null> {
  let listed: string;
  try {
    const self = await selfRemoteReason(run, path, copy);
    if (self) return self;
    listed = await run(['ls-remote', '--heads', '--tags', 'origin'], path);
  } catch (err) {
    return { why: 'failed', reason: `the remote could not be asked whether it has its commits: ${why(err)}` };
  }
  const tips = [...new Set(listed.split('\n').map(line => line.split('\t')[0]!).filter(sha => /^[0-9a-f]{40}$/.test(sha)))];
  /* A clone's own refs are all of it but its record of the remote's branches: notes, refs/original and refs of its own too. */
  const ahead = () => run(['rev-list', '--count', '--ignore-missing', ...(allRefs ? ['--exclude=refs/remotes/*', '--all'] : ['HEAD']), '--not', ...tips], path);
  let count = await ahead();
  if (count !== '0') {
    await run(FETCH_REMOTE, path).catch(() => '');
    count = await ahead();
  }
  return count === '0' ? null : { why: /^\d+$/.test(count) ? 'unpushed' : 'failed', reason: notPushed(count) };
}

/* Where a remote given as a folder of this machine is, a path or a file address, by the folder git runs in; null for a remote
   of another host, an address with a scheme or host:path as git reads them. */
function localRemote(url: string, cwd: string): string | null {
  if (/^file:/i.test(url)) {
    try {
      return fileURLToPath(url);
    } catch {
      return null;
    }
  }
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(url) || /^[^/]+:/.test(url) ? null : resolve(cwd, url);
}

/* Why a copy stays whose remote is the copy itself or a folder in it (git remote set-url origin .): its own branches would
   say every commit is on the remote, and they go with it (#2332). The address is git's own, its insteadOf applied. */
async function selfRemoteReason(run: CloneRun, path: string, copy: string): Promise<StayReason | null> {
  const local = localRemote((await run(['remote', 'get-url', 'origin'], path)).trim(), path);
  const at = local === null ? null : real(local), home = real(copy);
  return at && home && (at === home || at.startsWith(home + sep)) ? { why: 'unpushed', reason: 'its remote is in the copy itself, and goes with it' } : null;
}

/* A process of the node's that works in a folder or holds a file there open, as /proc says. */
export type Holder = { path: string; pid: string; name: string };

/* lsof's word on every process and the files it holds open, its working folder among them, in fields: p<pid>, c<name>,
   then n<path> for each file. */
const lsofOpen = async (): Promise<string> => (await promisify(execFile)('lsof', ['-n', '-P', '-w', '-F', 'pcn'], { maxBuffer: 256 * 1024 * 1024 })).stdout;

/* What lsof says works where: the paths of files only, by the process they are of. */
export function openIn(listed: string): Holder[] {
  const held: Holder[] = [];
  let pid = '', name = 'unknown';
  for (const line of listed.split('\n')) {
    const field = line[0], value = line.slice(1);
    if (field === 'p') [pid, name] = [value, 'unknown'];
    else if (field === 'c') name = value || 'unknown';
    else if (field === 'n' && pid && value.startsWith('/')) held.push({ path: value, pid, name });
  }
  return held;
}

/* Where the processes the node sees work and what files they hold open: by /proc, or by lsof where there is none, as on a
   Mac. Null where neither can be read, and then no copy can be told free. */
export async function processPaths(proc = '/proc', listOpen: () => Promise<string> = lsofOpen): Promise<Holder[] | null> {
  let pids: string[];
  try {
    pids = (await readdir(proc)).filter(name => /^\d+$/.test(name));
  } catch {
    return listOpen().then(openIn, () => null);
  }
  const held: Holder[] = [];
  for (const pid of pids) {
    const fds = await readdir(join(proc, pid, 'fd')).catch(() => [] as string[]);
    const paths = (await Promise.all([join(proc, pid, 'cwd'), ...fds.map(fd => join(proc, pid, 'fd', fd))].map(link => readlink(link).catch(() => '')))).filter(path => path.startsWith('/'));
    if (!paths.length) continue;
    const name = (await readFile(join(proc, pid, 'comm'), 'utf8').catch(() => '')).trim() || 'unknown';
    for (const path of paths) held.push({ path: path.replace(/ \(deleted\)$/, ''), pid, name });
  }
  return held;
}

/* Why a copy stays while something works in it: a process of the node's, or git, whose index.lock is there. */
async function busyReason(run: CloneRun, path: string, held: Holder[] | null): Promise<StayReason | null> {
  const at = real(path);
  if (!held || !at) return { why: 'failed', reason: 'the node cannot see which processes work in it' };
  const holder = held.find(one => one.path === at || one.path.startsWith(at + sep));
  if (holder) return { why: 'locked', reason: `process ${holder.pid} (${holder.name}) works in it` };
  const lock = (await run(['rev-parse', '--path-format=absolute', '--git-path', 'index.lock'], path)).trim();
  return (await lstat(lock).catch(() => null)) ? { why: 'locked', reason: 'git is at work in it, as its index.lock says' } : null;
}

/* What a closed task's copy needs before it goes: nothing in it on no remote, the remote asked, and then nothing at work in
   it, as the processes are right before it goes, looked at anew for each copy that may go. Measured by removing, it is
   looked at again after, as git last left it and as its processes are then. */
async function stayReason(run: CloneRun, path: string, allRefs: boolean, held: () => Promise<Holder[] | null>, removing?: (path: string) => Promise<void>): Promise<StayReason | null> {
  const stay = (await keepReason(run, path, allRefs, path)) ?? (await busyReason(run, path, await held()));
  if (stay || !removing) return stay;
  await removing(path);
  return (await keepReason(run, path, allRefs)) ?? (await busyReason(run, path, await held()));
}

/* How many entries the look for repositories in a folder git ignores goes through before it gives up. */
const NESTED_LOOK_MAX = 200_000;

/* The repositories in a folder git ignores as rebuilt, by a .git in them, as a tool makes one there (pip in .venv/src,
   CMake in build/_deps): their commits are their own, whatever the folder is called. Links are not followed. Null when the
   folder could not be looked through whole. */
async function nestedRepos(folder: string): Promise<string[] | null> {
  const found: string[] = [], waiting = [folder];
  let seen = 0;
  while (waiting.length) {
    const dir = waiting.pop()!;
    let entries: Dirent[];
    try {
      entries = await readdir(dir, { withFileTypes: true });
    } catch {
      return null;
    }
    for (const entry of entries) {
      if (++seen > NESTED_LOOK_MAX) return null;
      if (entry.name === '.git') found.push(dir);
      else if (entry.isDirectory()) waiting.push(join(dir, entry.name));
    }
  }
  return found;
}

/* Why a repository in a folder git ignores as rebuilt stays, as keepReason says of the repository itself. */
async function nestedKeepReason(run: CloneRun, path: string, folders: string[], remote: Asking): Promise<StayReason | null> {
  const home = real(path);
  return firstReason(folders, folder => folderKeepReason(run, path, home, folder, remote));
}

/* Why a repository in one folder git ignores as rebuilt keeps the copy. */
async function folderKeepReason(run: CloneRun, path: string, home: string | null, folder: string, remote: Asking): Promise<StayReason | null> {
  /* One the agent made a link since git named it holds nothing of the copy's, and the node, maybe root, does not follow it. */
  if (!(await lstat(join(path, folder)).catch(() => null))?.isDirectory()) return null;
  const repos = await nestedRepos(join(path, folder));
  if (!repos) return { why: 'failed', reason: `it holds too much in ${folder} to tell whether a repository there has work of its own` };
  return firstReason(repos, repo => ignoredRepoReason(run, path, home, repo, remote));
}

/* The first reason to stay of these, asked one after another. */
async function firstReason<T>(items: T[], reasonOf: (item: T) => Promise<StayReason | null>): Promise<StayReason | null> {
  for (const item of items) {
    const stay = await reasonOf(item);
    if (stay) return stay;
  }
  return null;
}

/* Why one repository in what git ignores stays: it leads outside the repository around it, or keepReason says why. */
async function ignoredRepoReason(run: CloneRun, path: string, home: string | null, repo: string, remote: Asking): Promise<StayReason | null> {
  const at = relative(path, repo);
  /* Not named: the look may have reached it through a link the agent put in since, into another's folder. */
  if (!home || !real(repo)?.startsWith(home + sep)) return { why: 'failed', reason: 'a repository in what it ignores leads outside it' };
  const stay = await keepReason(run, repo, true, remote);
  return stay && { ...stay, reason: `in the repository ${at} in what git ignores, ${stay.reason}`, ignored: [`${at}/`] };
}

/* Whether git is told to overlook changes of a file there: assume-unchanged (a small letter in ls-files -v) or skip-worktree
   (S) on a file that is in the worktree. A sparse checkout marks the files it leaves out so, which are not there. */
async function overlooked(run: CloneRun, path: string): Promise<boolean> {
  for (const line of (await run(['ls-files', '-v', '-z'], path)).split('\0')) {
    if (/^[a-z] /.test(line)) return true;
    if (line.startsWith('S ') && (await lstat(join(path, line.slice(2))).catch(() => null))) return true;
  }
  return false;
}

/* Its commits that no branch of the remote has: none once they are pushed, or merged into a branch that is. */
async function unpushedReason(run: CloneRun, path: string, allRefs: boolean): Promise<StayReason | null> {
  const ahead = await run(['rev-list', '--count', allRefs ? '--all' : 'HEAD', '--not', '--remotes'], path);
  if (ahead === '0') return null;
  return { why: /^\d+$/.test(ahead) ? 'unpushed' : 'failed', reason: notPushed(ahead) };
}

/* The refs a worktree has of its own, which git removes with it while its HEAD alone is looked at (#2332). */
const OWN_REFS = ['refs/worktree/', 'refs/bisect/', 'refs/rewritten/'];

/* Commits the clone's own record of its remote lacks: the remote itself is asked later, where it is to be. */
const localUnpushed = (run: CloneRun, path: string, allRefs: boolean, remote: Asking): Promise<StayReason | null> =>
  remote ? Promise.resolve(null) : unpushedReason(run, path, allRefs);

/* Of an ignored entry, what does not come back by itself: in the author check's reports, any file but those reports. */
const notRebuilt = (run: CloneRun, path: string, entry: string): Promise<string[]> =>
  isReports(entry) ? otherThanReports(run, path, entry) : Promise.resolve(rebuildable(entry) ? [] : [entry]);

/* What only a whole clone is asked: whether it has a remote at all, and changes stashed. */
async function cloneReason(run: CloneRun, path: string): Promise<StayReason | null> {
  if (!(await run(['remote'], path)).trim()) {
    return { why: 'unpushed', reason: 'it has no remote' };
  }
  if ((await run(['stash', 'list'], path)).trim()) {
    return { why: 'uncommitted', reason: 'it has stashed changes' };
  }
  return null;
}

/* What only a worktree is asked: refs of its own, which git removes with it. */
async function worktreeRefsReason(run: CloneRun, path: string): Promise<StayReason | null> {
  if ((await run(['for-each-ref', '--format=%(refname)', ...OWN_REFS], path)).trim()) {
    return { why: 'unpushed', reason: 'it has refs of its own worktree, which go with it' };
  }
  return null;
}

/* What git ignores in it that does not come back by itself, and then the repositories in what does. */
async function ignoredReason(run: CloneRun, path: string, remote: Asking): Promise<StayReason | null> {
  const listed = ownIgnored(await run(['ls-files', '-z', '--others', '--ignored', '--exclude-standard', '--directory'], path));
  const ignored = (await Promise.all(listed.map(entry => notRebuilt(run, path, entry)))).flat();
  if (ignored.length) {
    return { why: 'ignored', reason: `it holds what git ignores and no remote has: ${named(ignored)}`, ignored };
  }
  return nestedKeepReason(run, path, listed.filter(entry => entry.endsWith('/')), remote);
}

async function ownKeepReason(run: CloneRun, path: string, allRefs: boolean, remote: Asking = false): Promise<StayReason | null> {
  const clone = allRefs ? await cloneReason(run, path) : null;
  if (clone) return clone;
  if (await run(['status', '--porcelain', '--untracked-files=normal', '--ignore-submodules=none'], path)) {
    return { why: 'uncommitted', reason: 'it has changes that are not committed' };
  }
  if (await overlooked(run, path)) {
    return { why: 'uncommitted', reason: 'git is told to overlook changes of some of its files, which status does not show' };
  }
  const refs = allRefs ? null : await worktreeRefsReason(run, path);
  if (refs) return refs;
  const unpushed = await localUnpushed(run, path, allRefs, remote);
  if (unpushed) return unpushed;
  return ignoredReason(run, path, remote);
}

function remoteRepoName(url: string): string {
  const trimmed = url.trim().replace(/[\\/]+$/, '').replace(/\.git$/i, '');
  const slash = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf(':'));
  return slash >= 0 ? trimmed.slice(slash + 1) : trimmed;
}

async function standaloneTaskOfFolder(base: string, agentDir: string, clone: string, run: CloneRun): Promise<number> {
  const byBranch = TASK_BRANCH.exec(base);
  if (byBranch) {
    const originUrl = await run(['remote', 'get-url', 'origin'], clone).catch(() => '');
    return originUrl && remoteRepoName(originUrl) === base ? 0 : Number(byBranch[1]);
  }
  const bySuffix = /^(.+)-(\d+)$/.exec(base);
  if (!bySuffix) return 0;
  const [, prefix, num] = bySuffix;
  if ((await lstat(join(agentDir, prefix!, '.git')).catch(() => null))?.isDirectory()) return Number(num);
  const originUrl = await run(['remote', 'get-url', 'origin'], clone).catch(() => '');
  return originUrl && remoteRepoName(originUrl) === prefix ? Number(num) : 0;
}

/* The task a clone one folder down in the agent's folder is made for, by a number in that folder's name: design-<n>-src. */
const taskOfHolder = (clone: string, agentDir: string): number => {
  const holder = dirname(clone);
  if (real(dirname(holder)) !== real(agentDir)) return 0;
  const found = /(?:^|-)(\d+)(?:-|$)/.exec(basename(holder));
  return found ? Number(found[1]) : 0;
};

/* A standalone clone made specifically for one task (folder named task-<n>, release-check-<n>, or <repo>-<n>, or a clone in a
   folder of the agent's whose name has <n>, checked out on that task's branch, with no linked worktrees). Primary clones
   have no task suffix over their repo name and are never matched. held: what /proc says works where. */
export async function standaloneClosedCopy(
  clone: string,
  agentDir: string,
  tasks: TaskStates,
  run: CloneRun,
  removing?: (path: string) => Promise<void>,
  remove: (path: string) => Promise<void> = path => rm(path, { recursive: true, force: true }),
  held: () => Promise<Holder[] | null> = processPaths,
): Promise<ClosedCopy | null> {
  const folder = real(agentDir), at = real(clone);
  if (!folder || !at?.startsWith(folder + sep)) return null;
  const folderTask = dirname(at) === folder ? await standaloneTaskOfFolder(basename(clone), agentDir, clone, run) : taskOfHolder(at, folder);
  if (folderTask <= 0 || folderTask > tasks.upTo || tasks.open.includes(folderTask)) return null;
  const listed = treesOf(await run(['worktree', 'list', '--porcelain', '-z'], clone).catch(() => ''));
  if (listed.length !== 1) return null;
  const head = listed[0]!;
  const branchMatch = head.branch ? TASK_BRANCH.exec(head.branch) : null;
  if (!branchMatch || Number(branchMatch[1]) !== folderTask) return null;
  if (head.locked) return { path: clone, task: folderTask, removed: false, why: 'locked', reason: 'it is locked' };
  try {
    const stay = await stayReason(run, clone, true, held, removing);
    if (stay) return { path: clone, task: folderTask, removed: false, ...stay };
    await remove(clone);
    return { path: clone, task: folderTask, removed: true };
  } catch (err) {
    return { path: clone, task: folderTask, removed: false, why: 'failed', reason: `could not remove it: ${why(err)}` };
  }
}

/* Takes away the agent's worktrees of closed tasks, which hold the task's dependencies and fill the machine's disk. Only a
   worktree in the agent's folder, on a task's branch (or detached in a task folder), of a task that is done or cancelled, with
   nothing uncommitted in it, every commit of it on the remote, pushed or merged there, and only rebuildable ignored files goes,
   the way git itself removes one, so the clone's list of worktrees stays right; its branch stays in the clone. The clone itself
   and every other worktree stay. It names each closed task's worktree, whether it went, and why one that stays could not go.
   When removing is given (e.g. to measure size before removal), the copy is checked again after it returns, right before git
   removes it. One a process of the node's works in stays, and one whose commits the remote itself does not say it has. */
export async function closedCopies(checkout: string, agentDir: string, tasks: TaskStates, run: CloneRun, removing?: (path: string) => Promise<void>, held = processPaths): Promise<{ copies: ClosedCopy[]; problem: string | null }> {
  const folder = real(agentDir), open = new Set(tasks.open), copies: ClosedCopy[] = [], cloneBase = basename(checkout);
  if (!folder) return { copies, problem: null };
  const allTrees = treesOf(await run(['worktree', 'list', '--porcelain', '-z'], checkout));
  for (const tree of allTrees.slice(1)) {
    const n = taskOfTree(tree, cloneBase), at = real(tree.path);
    if (n <= 0 || n > tasks.upTo || open.has(n) || tree.prunable || !at?.startsWith(folder + sep)) continue;
    const kept = (why: KeptWhy, reason: string) => copies.push({ path: tree.path, task: n, removed: false, why, reason });
    if (tree.locked) {
      kept('locked', 'it is locked');
      continue;
    }
    try {
      const stay = await stayReason(run, tree.path, false, held, removing);
      if (stay) {
        copies.push({ path: tree.path, task: n, removed: false, ...stay });
        continue;
      }
      await run(['worktree', 'remove', tree.path], checkout);
    } catch (err) {
      kept('failed', `git could not remove it: ${why(err)}`);
      continue;
    }
    copies.push({ path: tree.path, task: n, removed: true });
  }
  let problem: string | null = null;
  if (copies.some(c => c.removed) || allTrees.slice(1).some(t => t.prunable)) {
    await run(['worktree', 'prune'], checkout).catch((err: unknown) => (problem = `git could not prune the list of worktrees of ${checkout}: ${why(err)}.`));
  }
  return { copies, problem };
}

/* The same, said in one line for each closed task's worktree, for the node's log at the start of an agent's turn. reach:
   the turn's way to its repository's host. */
export async function removeClosedCopies(checkout: string, agentDir: string, tasks: TaskStates, owner: Owner, git: Git = realGit, reach: Record<string, string> = {}): Promise<string[]> {
  const run = agentGit(agentDir, owner, git, reach);
  if (!run) return ["The worktrees of closed tasks stay: git would run in the agent's folder as root."];
  const { copies, problem } = await closedCopies(checkout, agentDir, tasks, run);
  const lines = copies.map(c => (c.removed ? `Removed the worktree of closed task #${c.task} at ${c.path}.` : `Kept the worktree of closed task #${c.task} at ${c.path}: ${c.reason}.`));
  return problem ? [...lines, problem] : lines;
}
