import { fstatSync, fsyncSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { agentUser, chownTree, ensurePasswd, FIRST_UID, loginUser, prepareFolder, secureNode, takesEntry, userFor, type FolderOps, type HeldEntry } from '../src/isolation.js';
import { builtinAdapters } from '../src/providers/index.js';
import { claudeAdapter } from '../src/providers/claude.js';
import { codexAdapter } from '../src/providers/codex.js';
import { kimiAdapter } from '../src/providers/kimi.js';
import { exitsCleanly, installPackage, interactiveLogin, runProgram } from '../src/providers/process.js';
import { PassThrough } from 'node:stream';

const tmp = () => mkdtempSync(join(tmpdir(), 'hh-iso-'));

vi.mock('node:fs', async importOriginal => {
  const real = await importOriginal<typeof import('node:fs')>();
  return { ...real, fsyncSync: vi.fn(real.fsyncSync), readFileSync: vi.fn(real.readFileSync), writeFileSync: vi.fn(real.writeFileSync) };
});

/* What each program was started as. A program asked to run as another user than this test's gets the system's answer to a
   node that is not root, recorded: the system refuses. */
const started = vi.hoisted(() => [] as { file: string; uid?: number; gid?: number }[]);
vi.mock('node:child_process', async importOriginal => {
  const original = await importOriginal<typeof import('node:child_process')>();
  return {
    ...original,
    spawn: (file: string, args: string[], options: import('node:child_process').SpawnOptions) => {
      started.push({ file, uid: options.uid, gid: options.gid });
      if (options.uid !== undefined && options.uid !== process.getuid?.()) throw Object.assign(new Error('spawn EPERM'), { code: 'EPERM', syscall: 'spawn' });
      return original.spawn(file === 'npm' ? join(args[args.indexOf('--prefix') + 1]!, 'bin', 'npm') : file, args, options);
    },
  };
});

function fakeOps(owners: Record<string, number> = {}, missing: string[] = []) {
  const calls: string[] = [];
  const ops: FolderOps = {
    mkdir: path => void calls.push(`mkdir ${path}`),
    exists: path => !missing.includes(path),
    owner: path => owners[path] ?? 0,
    chown: (path, uid, gid) => void calls.push(`chown1 ${path} ${uid}:${gid}`),
    chownTree: (path, uid, gid) => void calls.push(`chown ${path} ${uid}:${gid}`),
    chmod: (path, mode) => void calls.push(`chmod ${path} ${mode.toString(8)}`),
  };
  return { ops, calls };
}

describe('a folder handed to a new owner', () => {
  it("hands over its folders, its own files and links, and never a file another name shares, as the node's stored dependencies two worktrees take", () => {
    const root = mkdtempSync(join(tmpdir(), 'hh-chown-'));
    const stored = join(root, 'cache', 'payload', 'node_modules', 'pkg', 'index.js');
    mkdirSync(join(stored, '..'), { recursive: true });
    writeFileSync(stored, 'module.exports = 1;\n', { mode: 0o444 });
    const agent = join(root, 'agents', 'a');
    for (const tree of ['wt-1', 'wt-2']) {
      mkdirSync(join(agent, tree, 'node_modules', 'pkg'), { recursive: true });
      linkSync(stored, join(agent, tree, 'node_modules', 'pkg', 'index.js'));
    }
    writeFileSync(join(agent, 'wt-1', 'own.ts'), 'export {};\n');
    symlinkSync('own.ts', join(agent, 'wt-1', 'alias.ts'));
    const before = statSync(stored);
    const handed: string[] = [];
    chownTree(agent, 20001, 20001, (_entry, _uid, _gid, path) => void handed.push(relative(agent, path) || '.'));
    expect(handed.sort()).toEqual(['.', 'wt-1', 'wt-1/alias.ts', 'wt-1/node_modules', 'wt-1/node_modules/pkg', 'wt-1/own.ts', 'wt-2', 'wt-2/node_modules', 'wt-2/node_modules/pkg']);
    /* The stored file, which both worktrees' names are of, stays the node's, read-only. */
    const after = statSync(stored);
    expect([after.uid, after.gid, after.mode & 0o777, after.nlink]).toEqual([before.uid, before.gid, 0o444, 3]);
  });

  it('hands root every file of a tree the node takes for itself, one of two names too, which its former owner could change else', () => {
    const tree = mkdtempSync(join(tmpdir(), 'hh-chown-'));
    writeFileSync(join(tree, 'cli.js'), 'run();\n');
    linkSync(join(tree, 'cli.js'), join(tree, 'other-name.js'));
    const handed: string[] = [];
    chownTree(tree, 0, 0, (_entry, _uid, _gid, path) => void handed.push(relative(tree, path) || '.'));
    expect(handed.sort()).toEqual(['.', 'cli.js', 'other-name.js']);
  });

  /* Which file an owner change reached: the one the walk holds open, or the one at the name it gives in a folder it holds. */
  const inodeOf = (entry: HeldEntry): number => ('fd' in entry ? fstatSync(entry.fd) : lstatSync(entry.via)).ino;

  /* A tree whose folder `swap` names is swapped for a link to a folder outside, where the same names wait, once the owner change
     reached what the swap sets off on: a program of the user still running could do so (#2459). */
  const swapped = (swap: string, on: (path: string, root: string) => boolean) => {
    const parent = mkdtempSync(join(tmpdir(), 'hh-chown-')), outside = mkdtempSync(join(tmpdir(), 'hh-chown-outside-'));
    const root = join(parent, 'tree');
    mkdirSync(join(root, 'a'), { recursive: true });
    for (const name of ['f', 'g']) {
      writeFileSync(join(root, 'a', name), 'own\n');
      writeFileSync(join(outside, name), 'not the tree\'s\n');
      mkdirSync(join(outside, `${name}-folder`));
    }
    writeFileSync(join(root, 'b'), 'own\n');
    const theirs = new Set(readdirSync(outside).map(name => lstatSync(join(outside, name)).ino));
    const handed: string[] = [], reached: number[] = [];
    let done = false;
    chownTree(root, 20001, 20001, (entry, _uid, _gid, path) => {
      handed.push(relative(root, path) || '.');
      reached.push(inodeOf(entry));
      if (done || !on(path, root)) return;
      done = true;
      const place = join(root, swap);
      renameSync(place, `${place}-was`);
      symlinkSync(outside, place);
    });
    return { handed: handed.sort(), outside: reached.filter(ino => theirs.has(ino)) };
  };

  it('goes on in the very folder it holds once a program swapped it for a link, so nothing outside the tree changes hands (#2459)', () => {
    const { handed, outside } = swapped('a', (path, root) => path === join(root, 'a'));
    expect(outside).toEqual([]);
    expect(handed).toEqual(['.', 'a', 'a/f', 'a/g', 'b']);
  });

  it('reaches every entry of a folder through the folder it holds, not by its name, while a program puts a link at that name between two of them (#2459)', () => {
    const { handed, outside } = swapped('a', (path, root) => path.startsWith(`${join(root, 'a')}/`));
    expect(outside).toEqual([]);
    expect(handed).toEqual(['.', 'a', 'a/f', 'a/g', 'b']);
  });

  it('walks the very top folder it looked at, though a program puts a link in its place once its owner changed (#2459)', () => {
    const { handed, outside } = swapped('', (path, root) => path === root);
    expect(outside).toEqual([]);
    expect(handed).toEqual(['.', 'a', 'a/f', 'a/g', 'b']);
  });

  it("hands root a file of two names only where it was the tree's owner's, never another user's the owner gave a name in it", () => {
    const file = (uid: number, nlink: number) => ({ isDirectory: () => false, nlink, uid });
    expect(takesEntry(file(1000, 2), 0, 1000)).toBe(true);
    expect(takesEntry(file(1001, 2), 0, 1000)).toBe(false);
    expect(takesEntry(file(1001, 1), 0, 1000)).toBe(true);
    expect(takesEntry(file(1000, 2), 20001, 1000)).toBe(false);
    expect(takesEntry({ isDirectory: () => true, nlink: 3, uid: 1001 }, 0, 1000)).toBe(true);
  });
});

describe('userFor', () => {
  it('gives each subscription its own user from 20000, the same one after a restart', () => {
    const dir = tmp();
    expect(FIRST_UID).toBe(20000);
    expect(userFor(dir, 'sub-a', true)).toEqual({ uid: 20000, gid: 20000 });
    expect(userFor(dir, 'sub-b', true)).toEqual({ uid: 20001, gid: 20001 });
    expect(userFor(dir, 'sub-a', true)).toEqual({ uid: 20000, gid: 20000 });
    expect(JSON.parse(readFileSync(join(dir, 'users.json'), 'utf8'))).toEqual({ 'sub-a': 20000, 'sub-b': 20001 });
    expect(statSync(join(dir, 'users.json')).mode & 0o777).toBe(0o600);
  });

  it('gives no user when the node does not run as root', () => {
    expect(userFor(tmp(), 'sub-a', false)).toBeNull();
  });

  it.each([
    ['truncated JSON', '{"sub-a":'],
    ['an array', '[20000]'],
    ['a nonnumeric UID', '{"sub-a":"20000"}'],
    ['a UID outside the node range', '{"sub-a":0}'],
    ['a repeated UID', '{"sub-a":20000,"sub-b":20000}'],
  ])('stops allocation and leaves users.json in place when it contains %s', (_reason, saved) => {
    const dir = tmp();
    const file = join(dir, 'users.json');
    writeFileSync(file, saved, { mode: 0o600 });

    expect(() => userFor(dir, 'sub-c', true)).toThrow(/invalid users\.json/i);
    expect(readFileSync(file, 'utf8')).toBe(saved);
  });

  it('stops allocation and preserves the mapping when users.json cannot be read', () => {
    const dir = tmp();
    const file = join(dir, 'users.json');
    const saved = '{"sub-a":20000}';
    writeFileSync(file, saved, { mode: 0o600 });
    vi.mocked(readFileSync).mockImplementationOnce(() => { throw Object.assign(new Error('permission denied'), { code: 'EACCES' }); });

    expect(() => userFor(dir, 'sub-b', true)).toThrow(/cannot read users\.json.*permission denied/i);
    expect(readFileSync(file, 'utf8')).toBe(saved);
  });

  it('keeps the last complete mapping when a write stops partway through', async () => {
    const dir = tmp();
    const file = join(dir, 'users.json');
    userFor(dir, 'sub-a', true);
    const saved = readFileSync(file, 'utf8');
    const real = await vi.importActual<typeof import('node:fs')>('node:fs');
    vi.mocked(writeFileSync).mockImplementationOnce((target, data) => {
      real.writeFileSync(target, String(data).slice(0, 6));
      throw Object.assign(new Error('no space left'), { code: 'ENOSPC' });
    });

    expect(() => userFor(dir, 'sub-b', true)).toThrow(/no space left/i);
    expect(readFileSync(file, 'utf8')).toBe(saved);
    expect(readdirSync(dir)).toEqual(['users.json']);
    expect(userFor(dir, 'sub-b', true)).toEqual({ uid: 20001, gid: 20001 });
    expect(userFor(dir, 'sub-a', true)).toEqual({ uid: 20000, gid: 20000 });
    expect(statSync(file).mode & 0o777).toBe(0o600);
  });

  it('keeps the last complete mapping when flushing the temporary file fails', () => {
    const dir = tmp();
    const file = join(dir, 'users.json');
    userFor(dir, 'sub-a', true);
    const saved = readFileSync(file, 'utf8');
    vi.mocked(fsyncSync).mockImplementationOnce(() => { throw Object.assign(new Error('flush failed'), { code: 'EIO' }); });

    expect(() => userFor(dir, 'sub-b', true)).toThrow(/flush failed/i);
    expect(readFileSync(file, 'utf8')).toBe(saved);
    expect(readdirSync(dir)).toEqual(['users.json']);
  });
});

describe('agentUser', () => {
  /* CHOWN, DAC_OVERRIDE, FOWNER, KILL, SETGID, SETUID and SYS_PTRACE. */
  const ALL = 0x800eb;
  function system(uid: number, caps: number, passwd = 'root:x:0:0:root:/root:/bin/bash\nnode:x:1000:1000::/home/node:/bin/bash\n') {
    const dir = tmp();
    writeFileSync(join(dir, 'status'), `Name:\tnode\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\nCapEff:\t${caps.toString(16).padStart(16, '0')}\n`);
    writeFileSync(join(dir, 'passwd'), passwd);
    return { status: join(dir, 'status'), passwd: join(dir, 'passwd') };
  }

  it("runs a root node's agents as the image's node user, when root may hand them over and check their calls", () => {
    expect(agentUser(system(0, ALL))).toEqual({ uid: 1000, gid: 1000 });
    expect(agentUser(system(0, 0x1ffffffffff))).toEqual({ uid: 1000, gid: 1000 });
  });

  it('keeps agents as the node itself when it is not root, lacks a power for that, or has no node user', () => {
    expect(agentUser(system(1000, ALL))).toBeNull();
    expect(agentUser(system(0, ALL & ~(1 << 19)))).toBeNull();
    expect(agentUser(system(0, ALL & ~(1 << 7)))).toBeNull();
    expect(agentUser(system(0, ALL, 'root:x:0:0:root:/root:/bin/bash\n'))).toBeNull();
  });
});

/* The install command signs a plan in with docker exec, which may come without a power the running node has. */
describe('loginUser', () => {
  const ALL = 0x800eb;
  const SWITCH = (1 << 6) | (1 << 7);
  const system = (uid: number, caps: number, home: { uid: number; gid: number; folder?: boolean } | null) => {
    const dir = tmp();
    writeFileSync(join(dir, 'status'), `Name:\tnode\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\nCapEff:\t${caps.toString(16).padStart(16, '0')}\n`);
    writeFileSync(join(dir, 'passwd'), 'root:x:0:0:root:/root:/bin/bash\nnode:x:1000:1000::/home/node:/bin/bash\n');
    const ownerOf = (path: string) => (path === '/data/home' && home ? { folder: true, ...home } : null);
    return { status: join(dir, 'status'), passwd: join(dir, 'passwd'), ownerOf };
  };

  it("runs the program as the agents' user wherever the node may run its agents so", () => {
    expect(loginUser('/data/home', system(0, ALL, { uid: 1000, gid: 1000 }))).toEqual({ user: { uid: 1000, gid: 1000 } });
  });

  it('runs it as the home\'s owner from a root that may switch user but lacks another power of the node', () => {
    expect(loginUser('/data/home', system(0, ALL & ~(1 << 19), { uid: 1000, gid: 1000 }))).toEqual({ user: { uid: 1000, gid: 1000 } });
    expect(loginUser('/data/home', system(0, SWITCH, { uid: 1234, gid: 1235 }))).toEqual({ user: { uid: 1234, gid: 1235 } });
  });

  it("refuses, naming the home and what to do, a root that may not switch to the user who owns the agents' home", () => {
    for (const caps of [ALL & ~(1 << 7), ALL & ~(1 << 6), 0]) {
      const answer = loginUser('/data/home', system(0, caps, { uid: 1000, gid: 1000 }));
      expect(answer).toEqual({ refused: expect.stringContaining('/data/home') });
      expect('refused' in answer && answer.refused).toMatch(/SETUID and SETGID/);
    }
  });

  it('refuses a home that is not a folder', () => {
    expect(loginUser('/data/home', system(0, 0, { uid: 1000, gid: 1000, folder: false }))).toEqual({ refused: expect.stringContaining('/data/home') });
  });

  it('keeps the program as the node itself where its agents run so: a node that is not root, or a home of root or none yet', () => {
    expect(loginUser('/data/home', system(1000, ALL, { uid: 1000, gid: 1000 }))).toEqual({ user: null });
    expect(loginUser('/data/home', system(0, 0, { uid: 0, gid: 0 }))).toEqual({ user: null });
    expect(loginUser('/data/home', system(0, 0, null))).toEqual({ user: null });
  });
});

describe('secureNode', () => {
  it("keeps the node's own files and programs to root and gives the agents their homes and work folders", () => {
    const user = { uid: 1000, gid: 1000 };
    const { ops, calls } = fakeOps({ '/data': 1000, '/data/node.json': 1000, '/data/tools': 1000, '/data/sessions.json': 0, '/data/home': 1000 }, ['/data/users.json', '/data/login-url', '/data/removed', '/data/.hh-recordings', '/data/browsers']);
    secureNode('/data', user, ops);
    expect(calls).toEqual([
      'chown1 /data 0:0',
      'chmod /data 755',
      'chown1 /data/node.json 0:0',
      'chown /data/tools 0:0',
      'mkdir /data/home',
      'chmod /data/home 700',
      'mkdir /data/work',
      'chown /data/work 1000:1000',
      'chmod /data/work 700',
    ]);

    const { ops: ops2, calls: calls2 } = fakeOps(
      { '/data': 0, '/data/browser-error': 1000, '/data/home': 1000, '/data/work': 1000 },
      ['/data/node.json', '/data/sessions.json', '/data/users.json', '/data/login-url', '/data/removed', '/data/tools', '/data/.hh-recordings', '/data/browsers'],
    );
    secureNode('/data', user, ops2);
    expect(calls2).toContain('chown1 /data/browser-error 0:0');
  });

  it('takes back only the top of the shared browsers from an agent or a test run that held them: what they left in it must still read as theirs when the node looks at it', () => {
    const user = { uid: 1000, gid: 1000 };
    const held = fakeOps({ '/data/browsers': 20000 });
    secureNode('/data', user, held.ops);
    expect(held.calls.filter(call => call.includes('browsers'))).toEqual(['chown1 /data/browsers 0:0']);

    const roots = fakeOps({ '/data/browsers': 0 });
    secureNode('/data', user, roots.ops);
    expect(roots.calls.filter(call => call.includes('browsers'))).toEqual([]);
  });
});

describe('secureNode and the outbox', () => {
  it('makes outbox.jsonl root-owned when it exists, and leaves it alone when it does not', () => {
    const user = { uid: 1000, gid: 1000 };
    const missing = ['/data/node.json', '/data/sessions.json', '/data/users.json', '/data/login-url', '/data/removed', '/data/tools', '/data/.hh-recordings'];
    const owned = fakeOps({ '/data/outbox.jsonl': 1000 }, missing);
    secureNode('/data', user, owned.ops);
    expect(owned.calls).toContain('chown1 /data/outbox.jsonl 0:0');
    const absent = fakeOps({}, [...missing, '/data/outbox.jsonl']);
    secureNode('/data', user, absent.ops);
    expect(absent.calls.join('\n')).not.toContain('outbox.jsonl');
  });
});

describe('prepareFolder', () => {
  it('hands the folder to the user and closes it to everyone else', () => {
    const { ops, calls } = fakeOps();
    expect(prepareFolder('/data/subs/a', { uid: 20000, gid: 20000 }, ops)).toBe('/data/subs/a');
    expect(calls).toEqual(['mkdir /data/subs/a', 'chown /data/subs/a 20000:20000', 'chmod /data/subs/a 700']);
  });

  it('skips the walk over a folder the user already owns', () => {
    const { ops, calls } = fakeOps({ '/data/subs/a': 20000 });
    prepareFolder('/data/subs/a', { uid: 20000, gid: 20000 }, ops);
    expect(calls).toEqual(['mkdir /data/subs/a', 'chmod /data/subs/a 700']);
  });

  it('only makes the folder when there is no user', () => {
    const { ops, calls } = fakeOps();
    prepareFolder('/data/subs/a', null, ops);
    expect(calls).toEqual(['mkdir /data/subs/a']);
  });
});

describe('ensurePasswd', () => {
  it('adds the user to passwd and group once, so programs can look it up', () => {
    const dir = tmp();
    const files = { passwd: join(dir, 'passwd'), group: join(dir, 'group') };
    writeFileSync(files.passwd, 'root:x:0:0:root:/root:/bin/bash\n');
    writeFileSync(files.group, 'root:x:0:\n');
    ensurePasswd({ uid: 20000, gid: 20000 }, '/data/subs/a', files);
    ensurePasswd({ uid: 20000, gid: 20000 }, '/data/subs/a', files);
    expect(readFileSync(files.passwd, 'utf8')).toBe('root:x:0:0:root:/root:/bin/bash\nhh20000:x:20000:20000:Hornhoof agent:/data/subs/a:/bin/bash\n');
    expect(readFileSync(files.group, 'utf8')).toBe('root:x:0:\nhh20000:x:20000:\n');
  });
});

describe('runProgram as a user', () => {
  it('passes the uid and gid to the program', async () => {
    const user = { uid: process.getuid!(), gid: process.getgid!() };
    const done = await runProgram({ bin: 'node', args: ['-e', 'console.log(process.getuid())'], env: process.env, timeoutMs: 2_147_483_647, user });
    expect(done).toMatchObject({ code: 0, output: `${user.uid}\n` });
  });
});

describe('builtinAdapters', () => {
  it('prepares a separate home and work folder for each subscription as root', async () => {
    const dir = tmp();
    const { ops, calls } = fakeOps();
    const files = { passwd: join(dir, 'passwd'), group: join(dir, 'group') };
    writeFileSync(files.passwd, '');
    writeFileSync(files.group, '');
    const pick = builtinAdapters(dir, join(dir, 'tools'), { isRoot: true, ops, files });
    const job = (subscriptionId: string) => ({ type: 'job.run' as const, jobId: `job-${subscriptionId}`, subscriptionId, provider: 'anthropic_api' as const, prompt: 'hi', sessionId: null, model: null, timeoutMs: 1000, secret: null, instructions: null, toolToken: null });
    pick(job('sub-a'));
    pick(job('sub-b'));
    expect(calls).toContain(`chown ${join(dir, 'subs', 'sub-a')} 20000:20000`);
    expect(calls).toContain(`chown ${join(dir, 'subs', 'sub-b')} 20001:20001`);
    expect(readFileSync(files.passwd, 'utf8')).toContain(`hh20001:x:20001:20001:Hornhoof agent:${join(dir, 'subs', 'sub-b')}:/bin/bash`);
  });

  it("names the key's user and home, and hands a folder to that user", async () => {
    const dir = tmp();
    const { ops, calls } = fakeOps();
    const files = { passwd: join(dir, 'passwd'), group: join(dir, 'group') };
    writeFileSync(files.passwd, '');
    writeFileSync(files.group, '');
    const pick = builtinAdapters(dir, join(dir, 'tools'), { isRoot: true, ops, files });
    const adapter = pick({ type: 'job.run', jobId: 'job-a', subscriptionId: 'sub-a', provider: 'anthropic_api', prompt: 'hi', sessionId: null, model: null, timeoutMs: 1000, secret: null, instructions: null, toolToken: null });
    expect(adapter.owner).toMatchObject({ user: { uid: 20000, gid: 20000 }, home: join(dir, 'subs', 'sub-a') });
    adapter.owner!.prepare(join(dir, 'work', 'agents', 'a1'));
    expect(calls).toContain(`chown ${join(dir, 'work', 'agents', 'a1')} 20000:20000`);
  });

  it("gives each agent of one company key a user and home of its own, so none reads another's tool token", async () => {
    const dir = tmp();
    const { ops } = fakeOps();
    const files = { passwd: join(dir, 'passwd'), group: join(dir, 'group') };
    writeFileSync(files.passwd, '');
    writeFileSync(files.group, '');
    const pick = builtinAdapters(dir, join(dir, 'tools'), { isRoot: true, ops, files });
    const job = (key: string | null) => ({ type: 'job.run' as const, jobId: `job-${key}`, subscriptionId: 'sub-a', provider: 'anthropic_api' as const, prompt: 'hi', sessionId: null, model: null, timeoutMs: 1000, secret: null, instructions: null, toolToken: null, workspace: key ? { key, repo: null } : null });
    expect(pick(job('agent-1')).owner).toMatchObject({ user: { uid: 20000, gid: 20000 }, home: join(dir, 'agents', 'agent-1') });
    expect(pick(job('agent-2')).owner).toMatchObject({ user: { uid: 20001, gid: 20001 }, home: join(dir, 'agents', 'agent-2') });
    expect(pick(job(null)).owner).toMatchObject({ user: { uid: 20002, gid: 20002 }, home: join(dir, 'subs', 'sub-a') });
    expect(pick(job('agent-1')).owner).toMatchObject({ user: { uid: 20000, gid: 20000 } });
  });
});

/* A user this test cannot become: a program started as that user fails, which shows the user was passed on. */
describe("a root node's own runs of the agents' program", () => {
  const other = { uid: process.getuid!() + 1, gid: process.getgid!() + 1 };
  const io = () => ({ input: new PassThrough(), output: new PassThrough(), urlFile: join(tmp(), 'login-url') });
  const bin = 'agents-program';

  it("checks the sign-in and signs in as the agents' user, so the program leaves nothing in their home they cannot read", async () => {
    started.length = 0;
    expect(await exitsCleanly(process.execPath, ['-e', ''], process.env)).toBe(true);
    await expect(interactiveLogin(process.execPath, ['-e', ''], process.env, io())).resolves.toBeUndefined();
    expect(started.map(s => [s.uid, s.gid])).toEqual([[undefined, undefined], [undefined, undefined]]);
    started.length = 0;
    expect(await exitsCleanly(bin, [], process.env, other)).toBe(false);
    await expect(interactiveLogin(bin, [], process.env, io(), other)).rejects.toThrow();
    const home = tmp();
    expect(await claudeAdapter({ home, tools: home, bin, mode: 'plan', user: other }).loggedIn()).toBe(false);
    expect(await codexAdapter({ home, tools: home, bin, mode: 'plan', user: other }).loggedIn()).toBe(false);
    await expect(kimiAdapter({ home, tools: home, bin, user: other }).login(io())).rejects.toThrow();
    await expect(claudeAdapter({ home, tools: home, bin, mode: 'plan', user: other }).login(io())).rejects.toThrow();
    await expect(codexAdapter({ home, tools: home, bin, mode: 'plan', user: other }).login(io())).rejects.toThrow();
    const asAgents = started.filter(s => s.file === bin);
    expect(asAgents.length).toBeGreaterThanOrEqual(7);
    expect(asAgents.every(s => s.uid === other.uid && s.gid === other.gid)).toBe(true);
  });
});

describe.skipIf(process.getuid?.() === 0)("a root node's installation of the agents' program", () => {

  it("keeps npm's cache in the private installer home instead of in the agents' home", async () => {
    const tools = tmp();
    mkdirSync(join(tools, 'bin'));
    writeFileSync(join(tools, 'bin', 'npm'), `#!/bin/sh\nprintf '%s\\n' "$HOME" "$NPM_CONFIG_CACHE" > ${join(tools, 'cache')}\n`, { mode: 0o755 });
    await installPackage(tools, 'some-program');
    const [home, cache] = readFileSync(join(tools, 'cache'), 'utf8').trim().split('\n');
    expect(home).not.toBe(process.env.HOME);
    expect(cache).toBe(join(home!, 'cache'));
  });

  /* npm moves the program's folder aside under a name that never changes, and fails with ENOTEMPTY while an earlier,
     cut off installation's copy still lies there. */
  it('clears the copy a cut off installation left aside before npm runs, and nothing else', async () => {
    const tools = tmp();
    const scope = join(tools, 'lib', 'node_modules', '@anthropic-ai');
    mkdirSync(join(scope, '.claude-code-2DTsDk1V'), { recursive: true });
    writeFileSync(join(scope, '.claude-code-2DTsDk1V', 'cli.js'), '');
    for (const kept of ['claude-code', 'sdk', '.claude-code-notes']) mkdirSync(join(scope, kept));
    mkdirSync(join(tools, 'bin'));
    writeFileSync(join(tools, 'bin', 'npm'), `#!/bin/sh\nls -A ${scope} > ${join(tools, 'seen')}\n`, { mode: 0o755 });
    await installPackage(tools, '@anthropic-ai/claude-code');
    expect(readFileSync(join(tools, 'seen'), 'utf8').trim().split('\n').sort()).toEqual(['.claude-code-notes', 'claude-code', 'sdk']);
  });
});

