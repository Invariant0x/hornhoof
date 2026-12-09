import { randomUUID } from 'node:crypto';
import { appendFileSync, chmodSync, closeSync, constants, existsSync, fchownSync, fstatSync, fsyncSync, lchownSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync, type Stats } from 'node:fs';
import { join } from 'node:path';
import { OUTBOX_FILE } from './outbox.js';

/* The built-in node runs every company key's jobs under a Linux user of its own, so one key's agent never reads another's folders or the node's env. */

export type JobUser = { uid: number; gid: number };
export const FIRST_UID = 20000;
const LAST_UID = 0x7fffffff; // Node takes signed 32-bit IDs when spawning a process.

export const isRootUser = () => process.getuid?.() === 0;

/* Stable per subscription or agent, kept in <dir>/users.json. Null unless the node runs as root. */
export function userFor(dir: string, subscriptionId: string, isRoot = isRootUser()): JobUser | null {
  if (!isRoot) return null;
  const file = join(dir, 'users.json');
  const users = readUsers(file);
  if (Object.hasOwn(users, subscriptionId)) {
    const uid = users[subscriptionId]!;
    return { uid, gid: uid };
  }
  const uid = Object.values(users).reduce((highest, used) => Math.max(highest, used), FIRST_UID - 1) + 1;
  if (uid > LAST_UID) throw new Error('users.json has no UIDs left to assign.');
  writeUsers(dir, file, { ...users, [subscriptionId]: uid });
  return { uid, gid: uid };
}

function readUsers(file: string): Record<string, number> {
  let text: string | null;
  try {
    text = readUserFile(file);
  } catch (error) {
    throw new Error(`Cannot read users.json: ${error instanceof Error ? error.message : String(error)}`, { cause: error });
  }
  if (text === null) return {};
  let saved: unknown;
  try {
    saved = JSON.parse(text);
  } catch {
    throw new Error('Invalid users.json: expected valid JSON.');
  }
  if (!validUsers(saved)) throw new Error('Invalid users.json: expected a map of distinct node UIDs.');
  return saved;
}

function validUsers(saved: unknown): saved is Record<string, number> {
  if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return false;
  const uids: unknown[] = Object.values(saved);
  return uids.every(uid => typeof uid === 'number' && Number.isInteger(uid) && uid >= FIRST_UID && uid <= LAST_UID)
    && new Set(uids).size === uids.length;
}

/* Open the registry itself so a broken link cannot look like a missing file. */
function readUserFile(file: string): string | null {
  let fd: number;
  try {
    fd = openSync(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
    throw error;
  }
  try {
    if (!fstatSync(fd).isFile()) throw new Error('expected a regular file.');
    return readFileSync(fd, 'utf8');
  } finally {
    closeSync(fd);
  }
}

function writeUsers(dir: string, file: string, users: Record<string, number>): void {
  mkdirSync(dir, { recursive: true });
  const temporary = join(dir, `.users-${randomUUID()}.tmp`);
  const fd = openSync(temporary, 'wx', 0o600);
  try {
    try {
      writeFileSync(fd, JSON.stringify(users));
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
    renameSync(temporary, file);
  } catch (error) {
    try { unlinkSync(temporary); } catch { /* Preserve the original write error. */ }
    throw error;
  }
  const parent = openSync(dir, 'r');
  try {
    fsyncSync(parent);
  } finally {
    closeSync(parent);
  }
}

export type FolderOps = {
  mkdir(path: string): void;
  exists(path: string): boolean;
  owner(path: string): number;
  chown(path: string, uid: number, gid: number): void;
  chownTree(path: string, uid: number, gid: number): void;
  chmod(path: string, mode: number): void;
};

/* One entry of a tree as the walk reaches it: the file it holds open, or a name in a folder it holds open, at via. */
export type HeldEntry = { fd: number } | { via: string };
/* Changes the owner of one entry; path names it in the tree, for whoever watches. */
export type GiveEntry = (entry: HeldEntry, uid: number, gid: number, path: string) => void;
const giveEntry: GiveEntry = (entry, uid, gid) => {
  if ('fd' in entry) fchownSync(entry.fd, uid, gid);
  else lchownSync(entry.via, uid, gid);
};
type Handing = { uid: number; gid: number; give: GiveEntry; from: number };

/* A folder the walk holds open names itself and its entries here, whatever is put at its place meanwhile. */
const held = (fd: number, name?: string): string => (name === undefined ? `/proc/self/fd/${fd}` : `/proc/self/fd/${fd}/${name}`);
const FOLDER = constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW;
/* A file opened only to change its owner: never through a link, and with no wait should a fifo take its place. */
const FILE = constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK;

/* lchown and lstat, so a link an agent leaves in its folder never hands over a file outside it. Nor does a file of more
   than one name go to anyone but root: another name of it may be outside the folder, as the node's stored dependencies
   are, which worktrees take by hard links, read-only and the node's (#2332). Handed over, they would be the agent's to
   change for every worktree and test part that takes them. To root such a file goes only where takesEntry says.
   The walk holds each folder open from the top down and reaches its entries through it (#2459): no folder above an entry is
   looked up by its name again, so a link a program puts in place of one, the top one too, is never followed and nothing
   outside the tree changes hands. A folder or a file changes hands as the very one lstat saw, open; a link, or anything else
   that opens no file, as the name in the folder held. Whoever's programs could swap one are stopped before the tree is
   handed to them all the same. */
export function chownTree(path: string, uid: number, gid: number, give: GiveEntry = giveEntry, from = lstatSync(path).uid): void {
  handEntry(path, path, { uid, gid, give, from });
}

/* The entry at via, named path in the tree. */
function handEntry(via: string, path: string, handing: Handing): void {
  const stat = lstatSync(via);
  if (!takesEntry(stat, handing.uid, handing.from)) return;
  if (!stat.isDirectory() && !stat.isFile()) return handing.give({ via }, handing.uid, handing.gid, path);
  const fd = openSeen(via, stat, handing);
  if (fd === null) return;
  try {
    handing.give({ fd }, handing.uid, handing.gid, path);
    if (stat.isDirectory()) for (const name of readdirSync(held(fd))) handEntry(held(fd, name), join(path, name), handing);
  } finally {
    closeSync(fd);
  }
}

/* The folder or file at via, open, where it is the very one lstat saw there and the tree still takes it; else none. */
function openSeen(via: string, seen: Stats, handing: Handing): number | null {
  let fd: number;
  try {
    fd = openSync(via, seen.isDirectory() ? FOLDER : FILE);
  } catch {
    return null;
  }
  const now = fstatSync(fd);
  if (now.dev === seen.dev && now.ino === seen.ino && takesEntry(now, handing.uid, handing.from)) return fd;
  closeSync(fd);
  return null;
}

/* Whether a tree handed over takes this entry, from: the tree's owner before. A file of more than one name, another of which
   may be outside the tree, goes to root only where it is that owner's own, so the tree keeps no file the owner before may
   still change; another user's file the owner before gave a name in it stays that user's (#2332). To anyone but root it
   never goes. */
export function takesEntry(stat: { isDirectory(): boolean; nlink: number; uid: number }, uid: number, from: number): boolean {
  return stat.isDirectory() || stat.nlink <= 1 || (uid === 0 && stat.uid === from);
}

const REAL_OPS: FolderOps = {
  mkdir: path => void mkdirSync(path, { recursive: true }),
  exists: path => existsSync(path),
  owner: path => statSync(path).uid,
  chown: lchownSync,
  chownTree,
  chmod: chmodSync,
};

/* Makes the folder and gives it to the user, mode 0700. Files from before the user existed are handed over once. */
export function prepareFolder(path: string, user: JobUser | null, ops: FolderOps = REAL_OPS): string {
  ops.mkdir(path);
  if (user) {
    if (ops.owner(path) !== user.uid) ops.chownTree(path, user.uid, user.gid);
    ops.chmod(path, 0o700);
  }
  return path;
}

/* CHOWN, DAC_OVERRIDE, FOWNER, KILL, SETGID, SETUID and SYS_PTRACE: what a root node needs to run its agents as another
   user, reach their files and tell which of them calls its bridge. */
const AGENT_CAPS = [0, 1, 3, 5, 6, 7, 19].reduce((all, bit) => all | (1n << BigInt(bit)), 0n);

const field = (text: string, name: string) => new RegExp(`^${name}:\\s*(\\S+)`, 'm').exec(text)?.[1];

/* Agents of a personal plan share one sign-in, which their programs write for their own user only, so they all run as
   one user: the image's node user, apart from a node that runs as root. Null keeps them as the node itself, as nodes did
   before, when it is not root or may not do all that. */
export function agentUser({ status = '/proc/self/status', passwd = '/etc/passwd' } = {}): JobUser | null {
  let text = '';
  try {
    text = readFileSync(status, 'utf8');
  } catch {
    return null;
  }
  const caps = field(text, 'CapEff');
  if (field(text, 'Uid') !== '0' || !caps || (BigInt(`0x${caps}`) & AGENT_CAPS) !== AGENT_CAPS) return null;
  const entry = existsSync(passwd) ? readFileSync(passwd, 'utf8').split('\n').find(line => line.startsWith('node:')) : undefined;
  const [, , uid, gid] = entry?.split(':') ?? [];
  return uid && gid && /^\d+$/.test(uid) && /^\d+$/.test(gid) ? { uid: Number(uid), gid: Number(gid) } : null;
}

/* SETGID and SETUID: what a root process needs to start a program as another user. */
const SWITCH_CAPS = (1n << 6n) | (1n << 7n);

type HomeOwner = { uid: number; gid: number; folder: boolean };
const ownerOfPath = (path: string): HomeOwner | null => {
  try {
    const st = lstatSync(path);
    return { uid: st.uid, gid: st.gid, folder: st.isDirectory() };
  } catch {
    return null;
  }
};

export type LoginUser = { user: JobUser | null } | { refused: string };

/* Who the install command's sign-in and first setup run the plan's program as, in the agents' home. The user the node
   runs its agents as, where it may. docker exec can come without a power the running node has: such a root still never
   writes their home as root, so it runs the program as the home's owner when it may switch user, and refuses else. A node
   that is not root, or whose agents' home is root's or not there yet, runs it as itself, as its agents run. */
export function loginUser(home: string, { status = '/proc/self/status', passwd = '/etc/passwd', ownerOf = ownerOfPath } = {}): LoginUser {
  const agents = agentUser({ status, passwd });
  if (agents) return { user: agents };
  let text = '';
  try {
    text = readFileSync(status, 'utf8');
  } catch {
    return { user: null };
  }
  if (field(text, 'Uid') !== '0') return { user: null };
  const owner = ownerOf(home);
  if (!owner) return { user: null };
  if (!owner.folder) return { refused: `${home} is not a folder, so the program has no home to run in here. Ask Operations to look at this machine's node.` };
  if (owner.uid === 0) return { user: null };
  const caps = field(text, 'CapEff');
  if (caps && (BigInt(`0x${caps}`) & SWITCH_CAPS) === SWITCH_CAPS) return { user: { uid: owner.uid, gid: owner.gid } };
  return {
    refused:
      `This runs as root without SETUID and SETGID, so it cannot start the program as user ${owner.uid}, who owns ${home}, and stops here instead of leaving the program's files there to root. ` +
      "Give it SETUID and SETGID, as the install command gives the node's container, and run it again.",
  };
}

/* A command line that runs as the agents' user, from a node that runs as root. */
export const asAgent = (argv: string[], user: JobUser): string[] => ['setpriv', `--reuid=${user.uid}`, `--regid=${user.gid}`, '--init-groups', '--', ...argv];

/* A personal node that runs as root keeps its key, its records and the agent programs to itself: no agent can change
   where the node connects, read its key or swap a program or a browser another agent starts. The agents get their homes
   and work folders. Of the shared browsers only the top comes back here: the browser check drops what is not root's, and
   handed to root here what an agent or a test run left in them would pass that check, and run as root. */
export function secureNode(dir: string, user: JobUser, ops: FolderOps = REAL_OPS): void {
  if (ops.owner(dir) !== 0) ops.chown(dir, 0, 0);
  ops.chmod(dir, 0o755);
  for (const file of ['node.json', 'sessions.json', 'users.json', 'login-url', 'removed', 'browser-error', 'browsers', OUTBOX_FILE]) {
    const path = join(dir, file);
    if (ops.exists(path) && ops.owner(path) !== 0) ops.chown(path, 0, 0);
  }
  for (const tree of ['tools', '.hh-recordings']) {
    const path = join(dir, tree);
    if (ops.exists(path) && ops.owner(path) !== 0) ops.chownTree(path, 0, 0);
  }
  for (const sub of ['home', 'work']) prepareFolder(join(dir, sub), user, ops);
}

export type SystemFiles = { passwd: string; group: string };
const SYSTEM_FILES: SystemFiles = { passwd: '/etc/passwd', group: '/etc/group' };

function hasId(file: string, id: number): boolean {
  return existsSync(file) && readFileSync(file, 'utf8').split('\n').some(line => line.split(':')[2] === String(id));
}

function appendLine(file: string, line: string): void {
  const text = existsSync(file) ? readFileSync(file, 'utf8') : '';
  appendFileSync(file, (text && !text.endsWith('\n') ? '\n' : '') + line + '\n');
}

/* Programs such as git look the user up by uid, so it gets a passwd and group entry inside the container. */
export function ensurePasswd(user: JobUser, home: string, files: SystemFiles = SYSTEM_FILES): void {
  const name = `hh${user.uid}`;
  if (!hasId(files.passwd, user.uid)) appendLine(files.passwd, `${name}:x:${user.uid}:${user.gid}:Hornhoof agent:${home}:/bin/bash`);
  if (!hasId(files.group, user.gid)) appendLine(files.group, `${name}:x:${user.gid}:`);
}
