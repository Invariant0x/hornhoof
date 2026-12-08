/* The disk's care runs du, rm and dedupe's worker last in line for the machine's disk and processor (#2393): ionice's idle
   class and nice 19, each where the machine has it, and as before where it has neither, which the node says once. Fake
   ionice and nice on the PATH write down what they were asked to run and run it. Synthetic folders only. */
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, type Stats } from 'node:fs';
import { lstat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { checkTemp, folderBytes } from '../src/disk/clean.js';
import { runDedupeForOwner } from '../src/disk/dedupe.js';
import { LowPriority, lowPriority, removeLowly } from '../src/disk/low-priority.js';
import { removeOwned, removeOwnedLowly } from '../src/disk/runs.js';

const folders: string[] = [];
const folder = (name: string) => {
  const made = mkdtempSync(join(tmpdir(), `disk-low-${name}-`));
  folders.push(made);
  return made;
};
const PATH = process.env.PATH;
afterEach(() => {
  process.env.PATH = PATH;
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});

/* A folder of programs named ionice and nice that write each call to a log and then run what they were given. */
function fakeTools(): { bin: string; calls: () => string[] } {
  const bin = folder('bin'), log = join(bin, 'calls.log');
  const tool = (name: string, skip: number) => {
    writeFileSync(join(bin, name), `#!/bin/sh\necho "${name} $*" >> '${log}'\nshift ${skip}\nexec "$@"\n`);
    chmodSync(join(bin, name), 0o755);
  };
  tool('ionice', 1);
  tool('nice', 2);
  return { bin, calls: () => (existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n') : []) };
}

const withTools = (bin: string) => {
  process.env.PATH = `${bin}${delimiter}${PATH}`;
};

const fill = (path: string, bytes: number) => {
  mkdirSync(join(path, '..'), { recursive: true });
  writeFileSync(path, Buffer.alloc(bytes, 1));
};

describe('the commands of the disk care', () => {
  it('measure a folder with du under ionice -c3 and nice -n 19, and still read its size', async () => {
    const tools = fakeTools(), data = folder('data');
    fill(join(data, 'a.bin'), 64 * 1024);
    withTools(tools.bin);
    expect(await folderBytes(data)).toBeGreaterThanOrEqual(64 * 1024);
    expect(tools.calls()).toEqual([`ionice -c3 ${join(tools.bin, 'nice')} -n 19 du -skx -- ${data}`, `nice -n 19 du -skx -- ${data}`]);
  });

  /* The node walks its own folders of runs itself, with no command, and what the user of checks owns there goes with that user's
     rights alone (#2420): that rm the care runs last in line. */
  it("remove what the user of checks left in the folder of runs with rm as that user, under ionice -c3 and nice -n 19", async () => {
    const tools = fakeTools(), data = folder('data'), proc = folder('proc'), runs = join(data, 'runs'), left = join(runs, 'left');
    fill(join(left, 'out.bin'), 4096);
    withTools(tools.bin);
    /* The node is another user here, whose folder of runs it is, so the test's own folder in it is the user of checks'. */
    const node = { uid: process.getuid!() + 1, gid: process.getgid!() };
    const look = async (path: string): Promise<Stats> => {
      const seen = await lstat(path);
      return path === runs ? Object.assign(Object.create(seen) as Stats, node) : seen;
    };
    await checkTemp(data, () => false, undefined, { node, look, proc, remove: removeOwnedLowly }).clean();
    expect(existsSync(left)).toBe(false);
    expect(tools.calls()).toContain(`ionice -c3 ${join(tools.bin, 'nice')} -n 19 rm -rf --one-file-system -- ${left}`);
  });

  it("leave what a part's end removes at the machine's usual priority: rm as the owner, with neither ionice nor nice", async () => {
    const tools = fakeTools(), data = folder('data'), part = join(data, 'part');
    fill(join(part, 'out.bin'), 4096);
    withTools(tools.bin);
    expect(await removeOwned(part, { uid: process.getuid!(), gid: process.getgid!() }, 60_000)).toBe(true);
    expect(existsSync(part)).toBe(false);
    expect(tools.calls()).toEqual([]);
  });

  it("start dedupe's worker under ionice -c3 and nice -n 19", async () => {
    const tools = fakeTools(), store = folder('store'), tree = folder('tree');
    withTools(tools.bin);
    await runDedupeForOwner({ store, targets: [{ rootDir: tree, nodeModulesDir: join(tree, 'node_modules') }], isRoot: true, owner: { user: { uid: process.getuid!(), gid: process.getgid!() }, home: null } });
    expect(tools.calls()[0]).toMatch(new RegExp(`^ionice -c3 ${join(tools.bin, 'nice')} -n 19 ${process.execPath} .*dedupe-worker`));
  });

  it('remove a path whole with rm under ionice and nice, and take nothing it links to', async () => {
    const tools = fakeTools(), data = folder('data'), outside = folder('outside');
    fill(join(outside, 'keep.bin'), 10);
    fill(join(data, 'go', 'a.bin'), 10);
    const { symlinkSync } = await import('node:fs');
    symlinkSync(outside, join(data, 'go', 'link'));
    withTools(tools.bin);
    await removeLowly(join(data, 'go'));
    expect(existsSync(join(data, 'go'))).toBe(false);
    expect(existsSync(join(outside, 'keep.bin'))).toBe(true);
    expect(tools.calls()[0]).toBe(`ionice -c3 ${join(tools.bin, 'nice')} -n 19 rm -rf --one-file-system -- ${join(data, 'go')}`);
  });

  it('run as before where the machine has neither, and say so once', async () => {
    const lines: string[] = [], none = folder('none');
    const priority = new LowPriority({ path: () => none, log: line => lines.push(line) });
    expect(priority.command('du', ['-skx', '--', '/x'])).toEqual({ program: 'du', args: ['-skx', '--', '/x'] });
    expect(priority.command('rm', ['-rf', '--', '/y'])).toEqual({ program: 'rm', args: ['-rf', '--', '/y'] });
    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatch(/ionice.*nice/);
  });

  it('use the one of them the machine has', () => {
    const tools = fakeTools(), lines: string[] = [];
    rmSync(join(tools.bin, 'ionice'));
    const priority = new LowPriority({ path: () => tools.bin, log: line => lines.push(line) });
    expect(priority.command('du', ['-sk'])).toEqual({ program: join(tools.bin, 'nice'), args: ['-n', '19', 'du', '-sk'] });
    expect(lines).toEqual([expect.stringMatching(/ionice/)]);
  });

  it('is the one the disk care tells its log to', () => {
    expect(lowPriority).toBeInstanceOf(LowPriority);
  });
});
