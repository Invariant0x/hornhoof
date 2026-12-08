import { chmodSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync, writeFileSync, type Stats } from 'node:fs';
import { lstat, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { AuthorCheckPin } from '@hornhoof/protocol';
import { authorCrap, inAuthorFolder } from '../src/author-check.js';
import type { Remover, Rights } from '../src/disk/leftovers.js';
import { matchingAuthorPatch } from '../src/author-patch.js';

const BASE = 'a'.repeat(40);
const HEAD = 'b'.repeat(40);
const MAIN = 'c'.repeat(40);
const SOURCE = 'd'.repeat(40);
const PATCH_ID = 'e'.repeat(40);
const OTHER_ID = 'f'.repeat(40);
const uuid = '11111111-1111-4111-8111-111111111111';
const pin: AuthorCheckPin = { taskId: uuid, agentId: uuid, branch: 'task-1', baseCommit: BASE, commit: HEAD, repoUrlHash: 'a'.repeat(64), paths: ['logic/totals.ts'] };

function record(change = pin, stage: Partial<{ status: string; exitCode: number | null; reason: string }> = {}, score: number | null = 2) {
  return JSON.stringify({
    version: 1, submissionCommit: change.commit, checkCommit: change.commit, scope: { kind: 'changed', paths: change.paths },
    stages: ['format', 'lint', 'types', 'tests', 'crapper', 'dryer'].map(name => ({
      name, status: 'passed', exitCode: 0, ...(name === 'crapper' ? stage : {}),
    })),
    numbers: { worstCrap: score },
  });
}

describe('author check receipts', () => {
  it('reads the score only from a single consistent result for the pinned change', () => {
    expect(authorCrap([record()], pin)).toBe(2);
    expect(authorCrap([record(), record()], pin)).toBeNull();
    expect(authorCrap([record({ ...pin, commit: SOURCE })], pin)).toBeNull();
    expect(authorCrap([record({ ...pin, paths: ['README.md'] })], pin)).toBeNull();
    expect(authorCrap([record(pin, { status: 'failed', exitCode: 1 })], pin)).toBeNull();
  });

  it('requires the CRAP stage to account for an empty score explicitly', () => {
    expect(authorCrap([record(pin, {}, null)], pin)).toBeNull();
    expect(authorCrap([record(pin, { reason: 'no_new_or_grown_functions' }, null)], pin)).toBe(0);
  });

  it('distinguishes docs with no source from unknown CRAP', () => {
    const docs = { ...pin, paths: ['docs/guide.txt'] };
    expect(authorCrap([record(docs, { status: 'unavailable', exitCode: null, reason: 'no_source_changed' }, null)], docs)).toBe(0);
    expect(authorCrap([record(docs, { status: 'unavailable', exitCode: null, reason: 'no_coverage_adapter' }, null)], docs)).toBeNull();
  });
});

describe('clean cherry-pick proof from the repository mirror', () => {
  it.each([PATCH_ID, OTHER_ID, null])('uses only a full patch from the pinned line history (%s)', async sourcePatchId => {
    const candidatePatch = Buffer.from('candidate diff');
    const fullSourcePatch = Buffer.from('full source diff');
    const commands: string[][] = [];
    const read = (args: string[], input?: Buffer): Promise<Buffer> => {
      commands.push(args);
      if (args[0] === 'diff') return Promise.resolve(candidatePatch);
      if (args[0] === 'rev-list') return Promise.resolve(Buffer.from(sourcePatchId ? SOURCE + '\n' : ''));
      if (args[0] === 'diff-tree') return Promise.resolve(fullSourcePatch);
      if (input === candidatePatch) return Promise.resolve(Buffer.from(PATCH_ID + ' ' + '0'.repeat(40) + '\n'));
      if (input === fullSourcePatch) return Promise.resolve(Buffer.from(sourcePatchId + ' ' + SOURCE + '\n'));
      throw new Error('Unexpected Git command');
    };

    expect(await matchingAuthorPatch(pin, MAIN, read)).toBe(sourcePatchId === PATCH_ID ? SOURCE : null);
    expect(commands[1]).toEqual(['patch-id', '--stable']);
    expect(commands[2]).toContain(BASE);
    expect(commands[2]).toContain(MAIN);
    if (sourcePatchId) expect(commands[3]?.at(-1)).toBe(SOURCE);
  });
});

/* An author check works in a folder of the node's own in its folder of runs, and its user of checks in the folders the node
   made in it and gave them. A program of that user may slip past the stop when the check ends and, while the node's removal
   goes through, swap a folder for a link to anywhere; so what that user owns goes with their rights alone, once no program of
   theirs runs, and the node walks only its own folders that are still the ones it looked at (#2428). A test runs as one user,
   so which folders the user of checks owns is what the node is told when it looks at them. */
describe("an author check's folder once the check has ended", () => {
  const user = { uid: 20_001, gid: 20_001 };
  let base: string, runs: string, outside: string, quiet: string, alive: string;
  let removals: { path: string; as: Rights }[], lines: string[];

  beforeEach(() => {
    base = mkdtempSync(join(tmpdir(), 'author-folder-'));
    runs = join(base, 'runs'); outside = join(base, 'outside'); quiet = join(base, 'quiet'); alive = join(base, 'alive');
    for (const folder of [runs, outside, quiet, join(alive, '99999999')]) mkdirSync(folder, { recursive: true });
    writeFileSync(join(outside, 'kept'), 'not the node to take');
    writeFileSync(join(alive, '99999999', 'status'), `Name:\tnode\nState:\tS (sleeping)\nUid:\t${user.uid}\t${user.uid}\t${user.uid}\t${user.uid}\n`);
    removals = []; lines = [];
  });
  afterEach(() => rmSync(base, { recursive: true, force: true }));

  /* What the node sees of a path, with the folders named owned by the user of checks. */
  const theirs = (named: () => string[]) => async (path: string): Promise<Stats> => {
    const seen = await lstat(path);
    return named().includes(path) ? Object.assign(Object.create(seen) as Stats, { uid: user.uid, gid: user.gid }) : seen;
  };
  /* A removal with the owner's rights, which a test, being one user, makes as itself. */
  const remove: Remover = async (path, as) => {
    removals.push({ path, as });
    await rm(path, { recursive: true, force: true });
    return true;
  };
  const leftIn = (folder: string) => {
    for (const name of ['home', 'repo']) {
      mkdirSync(join(folder, name));
      writeFileSync(join(folder, name, 'left'), 'left over');
    }
  };

  it("goes whole once its user's programs have ended, what that user owns with their rights, and the log says nothing", async () => {
    let root = '';
    const look = theirs(() => [join(root, 'home'), join(root, 'repo')]);
    const scored = await inAuthorFolder(runs, user, { proc: quiet, runs: { proc: quiet, look, remove }, log: line => lines.push(line) }, folder => {
      root = folder;
      leftIn(folder);
      return Promise.resolve('scored');
    });

    expect(scored).toBe('scored');
    expect(readdirSync(runs)).toEqual([]);
    expect(removals.map(removal => removal.path).sort()).toEqual([join(root, 'home'), join(root, 'repo')]);
    expect(lines).toEqual([]);
  });

  it("keeps the folder while a program of its user outlived the stop, and the node's log says why", async () => {
    let root = '';
    const look = theirs(() => [join(root, 'home'), join(root, 'repo')]);
    /* The stop finds no program of the user; by the time the folder goes, one that forked past it runs. */
    const scored = await inAuthorFolder(runs, user, { proc: quiet, runs: { proc: alive, look, remove }, log: line => lines.push(line) }, folder => {
      root = folder;
      leftIn(folder);
      return Promise.resolve('scored');
    });

    expect(scored).toBe('scored');
    expect(readdirSync(root).sort()).toEqual(['home', 'repo']);
    expect(removals).toEqual([]);
    expect(lines).toEqual([`The author check's folder could not be removed: ${[join(root, 'home'), join(root, 'repo')].map(path => `${path} stays: a program of user ${user.uid} still runs`).join('; ')}`]);
  });

  it("never walks a folder of its own swapped for a link out, and gives its user's folders to that user's removal", async () => {
    let root = '';
    const users = () => [join(root, 'home'), join(root, 'repo')];
    /* When the node looked, tmp was the folder of its own it made for the check; by the time it walks it, a link out. */
    const look = (path: string) => (path === join(root, 'tmp') ? lstat(outside) : theirs(users)(path));
    await inAuthorFolder(runs, user, { proc: quiet, runs: { proc: quiet, look, remove }, log: line => lines.push(line) }, folder => {
      root = folder;
      leftIn(folder);
      symlinkSync(outside, join(folder, 'tmp'));
      return Promise.resolve(null);
    });

    expect(readdirSync(outside)).toEqual(['kept']);
    expect(removals.map(removal => removal.path).sort()).toEqual(users().sort());
    expect(removals.map(removal => removal.as)).toEqual([user, user]);
    expect(lines).toEqual([`The author check's folder could not be removed: ${join(root, 'tmp')} stays: it changed while the node looked at it`]);
  });

  it("keeps user folders and logs why without losing work's result or error when /proc cannot be listed", async () => {
    let root = '';
    const look = theirs(() => [join(root, 'home'), join(root, 'repo')]);
    const scored = await inAuthorFolder(runs, user, { proc: join(base, 'no-proc'), runs: { look, remove }, log: line => lines.push(line) }, folder => {
      root = folder;
      leftIn(folder);
      return Promise.resolve('scored');
    });

    expect(scored).toBe('scored');
    expect(readdirSync(root).sort()).toEqual(['home', 'repo']);
    expect(removals).toEqual([]);
    expect(lines).toEqual([`The author check's folder could not be removed: ${[join(root, 'home'), join(root, 'repo')].map(path => `${path} stays: the processes of the machine cannot be read`).join('; ')}`]);

    lines = [];
    await expect(inAuthorFolder(runs, user, { proc: join(base, 'no-proc'), runs: { remove }, log: line => lines.push(line) }, () => Promise.reject(new Error('checkout failed')))).rejects.toThrow('checkout failed');
    expect(lines).toEqual([]);
  });

  it("uses removeOwned and options.proc by default, unlinking user symlinks and opening read-only subfolders", async () => {
    const me = { uid: process.getuid!(), gid: process.getgid!() };
    const node = { uid: me.uid + 42, gid: me.gid + 42 };
    let root = '';
    const scored = await inAuthorFolder(runs, me, {
      proc: quiet,
      runs: {
        node,
        look: async path => {
          const seen = await lstat(path);
          return path === runs || path === root ? Object.assign(Object.create(seen) as Stats, node) : seen;
        },
      },
      log: line => lines.push(line),
    }, folder => {
      root = folder;
      leftIn(folder);
      mkdirSync(join(folder, 'repo', 'locked'), { mode: 0o700 });
      writeFileSync(join(folder, 'repo', 'locked', 'mod'), 'x');
      chmodSync(join(folder, 'repo', 'locked'), 0o500);
      symlinkSync(join(outside, 'kept'), join(folder, 'repo', 'out-link'));
      return Promise.resolve('scored');
    });

    expect(scored).toBe('scored');
    expect(readdirSync(runs)).toEqual([]);
    expect(readdirSync(outside)).toEqual(['kept']);
    expect(lines).toEqual([]);
  });

  it('treats a zombie thread-group leader with live worker threads as still running', async () => {
    const threaded = join(base, 'threaded');
    mkdirSync(join(threaded, '777'), { recursive: true });
    writeFileSync(join(threaded, '777', 'status'), `Name:\tworker\nState:\tZ (zombie)\nUid:\t${user.uid}\t${user.uid}\t${user.uid}\t${user.uid}\nThreads:\t2\n`);
    let root = '';
    const look = theirs(() => [join(root, 'home'), join(root, 'repo')]);
    await inAuthorFolder(runs, user, { proc: quiet, runs: { proc: threaded, look, remove }, log: line => lines.push(line) }, folder => {
      root = folder;
      leftIn(folder);
      return Promise.resolve('scored');
    });

    expect(removals).toEqual([]);
    expect(lines).toEqual([`The author check's folder could not be removed: ${[join(root, 'home'), join(root, 'repo')].map(path => `${path} stays: a program of user ${user.uid} still runs`).join('; ')}`]);
  });
});
