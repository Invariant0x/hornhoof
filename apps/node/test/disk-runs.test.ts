import { chmodSync, existsSync, mkdirSync, mkdtempSync, renameSync, rmSync, symlinkSync, writeFileSync, type Stats } from 'node:fs';
import { lstat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { checkTemp } from '../src/disk/clean.js';
import { removeAs, type Remover, type Rights } from '../src/disk/leftovers.js';

/* The node empties its folder of runs while no check runs. The parts' own folders in it belong to the user of checks, whose
   program may outlive its part, so what is in them goes with that user's rights and never with the node's (#2420). A test
   runs as one user, so which of its folders another user owns is what the node is told when it looks at them. */

const me: Rights = { uid: process.getuid!(), gid: process.getgid!() };
const CHECKS = 4242;
let root: string, dir: string, runs: string, outside: string, proc: string;
let removals: { path: string; as: Rights; whole: boolean }[], lines: string[];

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'disk-runs-'));
  dir = join(root, 'node'); runs = join(dir, 'runs'); outside = join(root, 'outside'); proc = join(root, 'proc');
  mkdirSync(runs, { recursive: true }); mkdirSync(outside); mkdirSync(proc);
  writeFileSync(join(outside, 'kept'), 'not the node to take');
  removals = []; lines = [];
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

const file = (path: string) => {
  mkdirSync(join(path, '..'), { recursive: true });
  writeFileSync(path, 'left over');
};

/* What the node sees of a path, with the folders named owned by the user of checks. */
const owned = (paths: string[], change: Partial<Record<'uid' | 'gid' | 'dev', number>> = { uid: CHECKS, gid: CHECKS }) => async (path: string): Promise<Stats> => {
  const seen = await lstat(path);
  return paths.includes(path) ? Object.assign(Object.create(seen) as Stats, change) : seen;
};

/* A removal as the owner of a folder, which a test, being one user, makes as itself. It notes whether the folder was still
   whole when it came, so that the node took nothing of it with its own rights first. */
const remove: Remover = async (path, as, ms) => {
  removals.push({ path, as, whole: existsSync(join(path, 'file')) });
  return removeAs(path, me, ms);
};

/* A process on the machine, as /proc has it. */
const running = (pid: number, uid: number, state = 'S (sleeping)') => {
  mkdirSync(join(proc, String(pid)));
  writeFileSync(join(proc, String(pid), 'status'), `Name:\tnode\nState:\t${state}\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\nGid:\t${uid}\t${uid}\t${uid}\t${uid}\n`);
};

const clean = (look: (path: string) => Promise<Stats> = lstat, options: { remove?: Remover | null; proc?: string } = {}) =>
  checkTemp(dir, () => false, undefined, {
    node: me, proc: options.proc ?? proc, look, log: line => lines.push(line),
    ...(options.remove === null ? {} : { remove: options.remove ?? remove }),
  }).clean();

describe('the folder of runs, emptied while no check runs', () => {
  it('takes away what parts left in folders of the node as before', async () => {
    file(join(runs, 'part-1', 'tmp', 'cache', 'a'));
    file(join(runs, 'author-check-x', 'repo', 'b'));
    file(join(runs, 'part-2', 'builders', 'unit-y', 'c'));
    await clean();
    expect(existsSync(runs)).toBe(true);
    expect(existsSync(join(runs, 'part-1'))).toBe(false);
    expect(existsSync(join(runs, 'author-check-x'))).toBe(false);
    expect(existsSync(join(runs, 'part-2'))).toBe(false);
    expect(removals).toEqual([]);
  });

  it("removes a folder of the user of checks with that user's rights alone, and the node takes nothing in it itself", async () => {
    const repo = join(runs, 'part-1', 'repo');
    file(join(repo, 'file'));
    file(join(runs, 'part-1', 'log'));
    await clean(owned([repo]));
    expect(removals).toEqual([{ path: repo, as: { uid: CHECKS, gid: CHECKS }, whole: true }]);
    expect(existsSync(join(runs, 'part-1'))).toBe(false);
  });

  it('removes a link out of a part to anywhere and never what it points to, in a folder of the node or of the user of checks', async () => {
    const repo = join(runs, 'part-1', 'repo');
    file(join(repo, 'file'));
    symlinkSync(outside, join(repo, 'away'));
    symlinkSync(outside, join(runs, 'part-1', 'away'));
    symlinkSync(join(outside, 'kept'), join(runs, 'part-1', 'one'));
    await clean(owned([repo]));
    expect(existsSync(join(runs, 'part-1'))).toBe(false);
    expect(existsSync(join(outside, 'kept'))).toBe(true);
    expect(removals.map(one => one.as)).toEqual([{ uid: CHECKS, gid: CHECKS }]);
  });

  it('never walks through a folder that turned into a link after the node looked at it, and says so', async () => {
    const sub = join(runs, 'part-1', 'sub');
    file(join(sub, 'one'));
    mkdirSync(join(outside, 'deep'));
    writeFileSync(join(outside, 'deep', 'one'), 'not the node to take');
    const swapped = async (path: string): Promise<Stats> => {
      const seen = await lstat(path);
      if (path === sub && seen.isDirectory()) {
        renameSync(sub, join(root, 'moved'));
        symlinkSync(join(outside, 'deep'), sub);
      }
      return seen;
    };
    await clean(swapped);
    expect(existsSync(join(outside, 'deep', 'one'))).toBe(true);
    expect(existsSync(join(outside, 'kept'))).toBe(true);
    expect(lines.some(line => line.includes(sub) && line.includes('changed'))).toBe(true);
    await clean();
    expect(existsSync(join(runs, 'part-1'))).toBe(false);
    expect(existsSync(join(outside, 'deep', 'one'))).toBe(true);
  });

  it('keeps the folders of a user whose program still runs, says so, and takes them once it has ended', async () => {
    const repo = join(runs, 'part-1', 'repo');
    file(join(repo, 'file'));
    running(77, CHECKS);
    running(78, me.uid);
    await clean(owned([repo]));
    expect(existsSync(join(repo, 'file'))).toBe(true);
    expect(removals).toEqual([]);
    expect(lines.some(line => line.includes(repo) && line.includes(String(CHECKS)))).toBe(true);
    rmSync(join(proc, '77'), { recursive: true });
    running(77, CHECKS, 'Z (zombie)');
    await clean(owned([repo]));
    expect(existsSync(join(runs, 'part-1'))).toBe(false);
  });

  it('keeps the folders of other users while it cannot read the processes of the machine', async () => {
    const repo = join(runs, 'part-1', 'repo');
    file(join(repo, 'file'));
    await clean(owned([repo]), { proc: join(root, 'no-proc') });
    expect(existsSync(join(repo, 'file'))).toBe(true);
    expect(removals).toEqual([]);
  });

  it('keeps the folders of other users when it has no way to take their rights', async () => {
    const repo = join(runs, 'part-1', 'repo');
    file(join(repo, 'file'));
    await clean(owned([repo]), { remove: null });
    expect(existsSync(join(repo, 'file'))).toBe(true);
  });

  it('never walks a folder of the node that others may write to, nor one on another disk', async () => {
    const open = join(runs, 'part-1', 'open'), mounted = join(runs, 'part-2', 'mounted');
    file(join(open, 'one'));
    chmodSync(open, 0o777);
    file(join(mounted, 'one'));
    await clean(owned([mounted], { dev: -1 }));
    expect(existsSync(join(open, 'one'))).toBe(true);
    expect(existsSync(join(mounted, 'one'))).toBe(true);
    expect(lines.some(line => line.includes(open))).toBe(true);
    expect(lines.some(line => line.includes(mounted))).toBe(true);
  });
});
