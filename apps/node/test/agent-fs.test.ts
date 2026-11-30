import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it, onTestFinished } from 'vitest';
import { agentFs, ownFs, repositoryFiles, type AgentFs, type RepositoryFiles } from '../src/agent-fs.js';

const me = { uid: process.getuid!(), gid: process.getgid!() };

describe.each([
  ['in the node itself', () => ownFs],
  ["in a process of the agents' own user", () => agentFs(me)],
])('file work in agent folders %s', (_name, make) => {
  let fs: AgentFs;
  afterEach(() => fs.stop());

  it('makes folders, writes files only the agent reads and reads them back', async () => {
    fs = make();
    const dir = join(mkdtempSync(join(tmpdir(), 'hh-afs-')), 'work', 'agent-1');
    await fs.mkdir(dir);
    expect(statSync(dir).isDirectory()).toBe(true);
    await fs.write(join(dir, 'AGENTS.md'), 'Be brief.\n');
    expect(readFileSync(join(dir, 'AGENTS.md'), 'utf8')).toBe('Be brief.\n');
    expect(statSync(join(dir, 'AGENTS.md')).mode & 0o777).toBe(0o600);
    await fs.write(join(dir, 'AGENTS.md'), 'Be kind.\n');
    expect(await fs.read(join(dir, 'AGENTS.md'))).toBe('Be kind.\n');
    expect(await fs.read(join(dir, 'missing.md'))).toBeNull();
  });

  it('replaces a link left in place of a file instead of writing through it', async () => {
    fs = make();
    const dir = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    writeFileSync(join(dir, 'node.json'), 'key');
    symlinkSync(join(dir, 'node.json'), join(dir, 'AGENTS.md'));
    await fs.write(join(dir, 'AGENTS.md'), 'Be brief.\n');
    expect(readFileSync(join(dir, 'node.json'), 'utf8')).toBe('key');
    expect(readFileSync(join(dir, 'AGENTS.md'), 'utf8')).toBe('Be brief.\n');
  });

  it('removes a folder whole, and copies one with its files and their modes', async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    const from = join(root, 'image', 'tdd');
    mkdirSync(join(from, 'scripts'), { recursive: true });
    writeFileSync(join(from, 'SKILL.md'), 'Test first.\n');
    writeFileSync(join(from, 'scripts', 'run.sh'), '#!/bin/sh\n', { mode: 0o755 });
    const to = join(root, 'work', '.agents', 'skills', 'tdd');
    await fs.mkdir(join(root, 'work', '.agents', 'skills'));
    await fs.copy(from, to);
    expect(readFileSync(join(to, 'SKILL.md'), 'utf8')).toBe('Test first.\n');
    expect(statSync(join(to, 'scripts', 'run.sh')).mode & 0o111).not.toBe(0);
    await fs.remove(to);
    expect(existsSync(to)).toBe(false);
    await fs.remove(to);
  });

  it('removes a link left in place of a folder, not what it points at', async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    mkdirSync(join(root, 'node'));
    writeFileSync(join(root, 'node', 'node.json'), 'key');
    symlinkSync(join(root, 'node'), join(root, 'tdd'));
    await fs.remove(join(root, 'tdd'));
    expect(existsSync(join(root, 'tdd'))).toBe(false);
    expect(readFileSync(join(root, 'node', 'node.json'), 'utf8')).toBe('key');
  });

  it("says whether there is a file or a folder at a path, as the agents' user sees it", async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    mkdirSync(join(root, 'repo', '.git'), { recursive: true });
    writeFileSync(join(root, 'tree.git'), 'gitdir: x\n');
    symlinkSync(join(root, 'repo', '.git'), join(root, 'linked'));
    mkdirSync(join(root, 'locked'));
    chmodSync(join(root, 'locked'), 0o000);
    expect(await fs.kind(join(root, 'repo', '.git'))).toBe('dir');
    expect(await fs.kind(join(root, 'tree.git'))).toBe('file');
    expect(await fs.kind(join(root, 'linked'))).toBe('dir');
    expect(await fs.kind(join(root, 'missing'))).toBeNull();
    expect(await fs.kind(join(root, 'tree.git', 'inside'))).toBeNull();
    expect(await fs.kind(join(root, 'locked', '.git'))).toBeNull();
    chmodSync(join(root, 'locked'), 0o755);
  });

  it('says what stands at a path itself, a link not followed, and reads only a plain file there, never through a link or from a pipe', async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    writeFileSync(join(root, 'plain'), 'text');
    mkdirSync(join(root, 'folder'));
    symlinkSync(join(root, 'plain'), join(root, 'linked'));
    symlinkSync(join(root, 'elsewhere'), join(root, 'dangling'));
    execFileSync('mkfifo', [join(root, 'pipe')]);
    expect(await fs.entry(join(root, 'plain'))).toBe('file');
    expect(await fs.entry(join(root, 'folder'))).toBe('dir');
    expect(await fs.entry(join(root, 'linked'))).toBe('link');
    expect(await fs.entry(join(root, 'dangling'))).toBe('link');
    expect(await fs.entry(join(root, 'pipe'))).toBe('other');
    expect(await fs.entry(join(root, 'missing'))).toBeNull();
    expect(await fs.entry(join(root, 'plain', 'inside'))).toBeNull();
    expect(await fs.readPlain(join(root, 'plain'))).toBe('text');
    expect(await fs.readPlain(join(root, 'missing'))).toBeNull();
    await expect(fs.readPlain(join(root, 'linked'))).rejects.toThrow(/link/);
    /* Nobody writes into the pipe, so reading it would wait for ever. */
    await expect(fs.readPlain(join(root, 'pipe'))).rejects.toThrow(/not a plain file/);
    await expect(fs.readPlain(join(root, 'folder'))).rejects.toThrow(/not a plain file/);
  });

  it('moves a folder into place with its links as they are, and never over anything already there', async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    const from = join(root, 'staging', 'node_modules');
    mkdirSync(join(from, '.bin'), { recursive: true });
    writeFileSync(join(from, 'dep'), 'locked');
    symlinkSync('../dep', join(from, '.bin', 'tool'));
    mkdirSync(join(root, 'repo'));
    const to = join(root, 'repo', 'node_modules');
    await fs.move(from, to);
    expect(readFileSync(join(to, 'dep'), 'utf8')).toBe('locked');
    expect(readlinkSync(join(to, '.bin', 'tool'))).toBe('../dep');
    expect(existsSync(from)).toBe(false);
    mkdirSync(from);
    writeFileSync(join(from, 'other'), 'theirs');
    await expect(fs.move(from, to)).rejects.toThrow(/already/);
    expect(readFileSync(join(to, 'dep'), 'utf8')).toBe('locked');
    /* A link that leads nowhere still stands in the way: nothing goes through it. */
    symlinkSync(join(root, 'elsewhere'), join(root, 'repo', 'linked'));
    await expect(fs.move(from, join(root, 'repo', 'linked'))).rejects.toThrow(/already/);
    expect(lstatSync(join(root, 'repo', 'linked')).isSymbolicLink()).toBe(true);
    expect(existsSync(join(root, 'elsewhere'))).toBe(false);
  });

  it('moves a single file or link into place as it is, and never over anything already there', async () => {
    fs = make();
    const root = mkdtempSync(join(tmpdir(), 'hh-afs-'));
    mkdirSync(join(root, 'staging')); mkdirSync(join(root, 'repo'));
    writeFileSync(join(root, 'staging', 'tool'), '#!/bin/sh\n', { mode: 0o755 });
    symlinkSync('tool', join(root, 'staging', 'alias'));
    await fs.move(join(root, 'staging', 'tool'), join(root, 'repo', 'tool'));
    await fs.move(join(root, 'staging', 'alias'), join(root, 'repo', 'alias'));
    expect(readFileSync(join(root, 'repo', 'tool'), 'utf8')).toBe('#!/bin/sh\n');
    expect(statSync(join(root, 'repo', 'tool')).mode & 0o777).toBe(0o755);
    expect(readlinkSync(join(root, 'repo', 'alias'))).toBe('tool');
    expect(existsSync(join(root, 'staging', 'tool'))).toBe(false);
    expect(lstatSync(join(root, 'staging')).isDirectory()).toBe(true);
    writeFileSync(join(root, 'staging', 'tool'), 'new');
    symlinkSync('elsewhere', join(root, 'staging', 'alias'));
    await expect(fs.move(join(root, 'staging', 'tool'), join(root, 'repo', 'tool'))).rejects.toThrow(/already/);
    await expect(fs.move(join(root, 'staging', 'alias'), join(root, 'repo', 'alias'))).rejects.toThrow(/already/);
    expect(readFileSync(join(root, 'repo', 'tool'), 'utf8')).toBe('#!/bin/sh\n');
    expect(readlinkSync(join(root, 'repo', 'alias'))).toBe('tool');
    expect(readFileSync(join(root, 'staging', 'tool'), 'utf8')).toBe('new');
  });

  it('says why a write failed', async () => {
    fs = make();
    const file = join(mkdtempSync(join(tmpdir(), 'hh-afs-')), 'file');
    writeFileSync(file, 'x');
    await expect(fs.write(join(file, 'inside'), 'y')).rejects.toThrow(/ENOTDIR/);
    expect(existsSync(join(file, 'inside'))).toBe(false);
  });
});

/* The helper's own work, loaded here: what its processes do, seen by the test. */
const { OPS } = createRequire(import.meta.url)('../hh-fs.cjs') as { OPS: Record<string, (message: object) => never> };
const loaded = (): RepositoryFiles => ({
  entry: async path => OPS.reach!({ path }),
  files: async (path, under, max) => OPS.files!({ path, under, max }),
  readWithin: async (path, under, max) => OPS.readWithin!({ path, under, max }),
  digests: async (paths, under, max, budget) => OPS.digests!({ paths, under, max, budget }),
  stop() {},
});

describe.each([
  ["in a process of the node's own user", () => repositoryFiles(null)],
  ["in a process of the agents' user", () => repositoryFiles(me)],
  ['by the work such a process does', loaded],
])('reading a repository %s (#2242)', (_name, make) => {
  let files: RepositoryFiles;
  afterEach(() => files.stop());
  function tree() {
    const root = mkdtempSync(join(tmpdir(), 'hh-repo-files-')), other = mkdtempSync(join(tmpdir(), 'hh-repo-other-'));
    for (const file of ['a/b/c.txt', 'a/d.txt', 'a/node_modules/e.txt', 'a/.git/f']) { mkdirSync(join(root, file, '..'), { recursive: true }); writeFileSync(join(root, file), file); }
    writeFileSync(join(other, 'secret.txt'), 'secret');
    symlinkSync(join(other, 'secret.txt'), join(root, 'a', 'link.txt'));
    symlinkSync(other, join(root, 'a', 'linked'));
    execFileSync('mkfifo', [join(root, 'a', 'pipe')]);
    return { root, other };
  }

  it('lists the plain files below a folder, following no link', async () => {
    files = make();
    const { root } = tree();
    expect((await files.files(join(root, 'a'), root, 100)).sort()).toEqual([join(root, 'a/b/c.txt'), join(root, 'a/d.txt')]);
    expect(await files.files(join(root, 'a/d.txt'), root, 100)).toEqual([join(root, 'a/d.txt')]);
    expect(await files.files(join(root, 'a/linked'), root, 100)).toEqual([]);
    expect(await files.files(join(root, 'a/missing'), root, 100)).toEqual([]);
    await expect(files.files(join(root, 'a'), root, 2)).rejects.toThrow(/holds more than 2 files and folders/);
  });

  it('reads only a plain file below the folder, of a bounded size', async () => {
    files = make();
    const { root, other } = tree();
    expect(await files.readWithin(join(root, 'a/d.txt'), root, 100)).toBe('a/d.txt');
    expect(await files.readWithin(join(root, 'a/missing'), root, 100)).toBeNull();
    await expect(files.readWithin(join(root, 'a/d.txt'), root, 3)).rejects.toThrow(/is larger than 3 bytes/);
    await expect(files.readWithin(join(root, 'a/link.txt'), root, 100)).rejects.toThrow(/is a link/);
    await expect(files.readWithin(join(root, 'a/linked/secret.txt'), root, 100)).rejects.toThrow(/is a link/);
    await expect(files.readWithin(join(other, 'secret.txt'), root, 100)).rejects.toThrow(/is not below/);
    await expect(files.readWithin(join(root, 'a/pipe'), root, 100)).rejects.toThrow(/is not a plain file/);
    await expect(files.readWithin('/dev/zero', '/dev', 100)).rejects.toThrow(/is not a plain file/);
  });

  it('gives the digest of each file, in their order', async () => {
    files = make();
    const { root } = tree();
    const sha = (text: string) => createHash('sha256').update(text).digest('hex');
    expect(await files.digests([join(root, 'a/d.txt'), join(root, 'a/b/c.txt')], root, 100)).toEqual([sha('a/d.txt'), sha('a/b/c.txt')]);
    await expect(files.digests([join(root, 'a/link.txt')], root, 100)).rejects.toThrow(/is a link/);
  });

  it('reads no more of the files of one digest than their budget together, each within its own limit', async () => {
    files = make();
    const { root } = tree();
    const both = [join(root, 'a/d.txt'), join(root, 'a/b/c.txt')];
    expect(await files.digests(both, root, 100, 16)).toHaveLength(2);
    await expect(files.digests(both, root, 100, 15)).rejects.toThrow(/larger than 15 bytes together/);
  });

  it('says what stands at a path, and nothing where it cannot reach', async () => {
    files = make();
    const { root } = tree();
    const stands = (path: string) => files.entry(join(root, path));
    expect(await Promise.all(['a', 'a/d.txt', 'a/link.txt', 'a/pipe', 'a/missing', 'a/d.txt/under', 'a/'.padEnd(5000, 'x')].map(stands)))
      .toEqual(['dir', 'file', 'link', 'other', null, null, null]);
    expect(await files.readWithin(join(root, 'a/d.txt/under'), root, 100)).toBeNull();
    await expect(files.digests([join(root, 'a/missing')], root, 100)).rejects.toThrow(/missing is gone/);
    expect(await files.files(dirname(root), root, 100)).toEqual([]);
  });

  it("never leads out of the folder through a '..' after a link", async () => {
    files = make();
    const parent = mkdtempSync(join(tmpdir(), 'hh-repo-up-')), root = join(parent, 'repo');
    mkdirSync(join(root, 'a'), { recursive: true });
    mkdirSync(join(parent, 'other'));
    writeFileSync(join(parent, 'escape.txt'), 'outside');
    symlinkSync(join(parent, 'other'), join(root, 'a', 'up'));
    /* By its names the path is a/escape.txt of the repository, which is not there; through the link it is beside it. */
    expect(await files.readWithin(`${root}/a/up/../escape.txt`, root, 100)).toBeNull();
    await expect(files.digests([`${root}/a/up/../escape.txt`], root, 100)).rejects.toThrow(/is gone/);
    expect((await files.files(`${root}/a/up/..`, root, 100)).filter(path => path.includes('escape'))).toEqual([]);
  });

  it('answers again after its process ended', async () => {
    files = make();
    const { root } = tree();
    expect(await files.entry(join(root, 'a'))).toBe('dir');
    files.stop();
    expect(await files.entry(join(root, 'a/d.txt'))).toBe('file');
  });
});

describe.each([
  ["of the node's own user", () => repositoryFiles(null)],
  ["of the agents' user", () => repositoryFiles(me)],
])('a repository helper %s, once what asked stops waiting (#2242)', (_name, make) => {
  /* Where a promise stands once what is already due has run: no clock decides it. */
  const standing = async (asked: Promise<unknown>) => {
    let state = 'waiting';
    void asked.then(() => { state = 'answered'; }, () => { state = 'failed'; });
    await new Promise(done => setImmediate(done));
    return state;
  };

  it('fails what was asked of it at once, as the agents can stop it, and answers the next request with another', async () => {
    const files = make();
    onTestFinished(() => files.stop());
    const root = mkdtempSync(join(tmpdir(), 'hh-repo-stop-'));
    expect(await files.entry(root)).toBe('dir');
    const stop = new AbortController();
    const asked = files.entry(root, stop.signal);
    stop.abort(new Error('the check ended'));
    expect(await standing(asked)).toBe('failed');
    await expect(asked).rejects.toThrow(/stopped: the check ended/);
    expect(await files.entry(root)).toBe('dir');
    await expect(files.entry(root, stop.signal)).rejects.toThrow(/stopped: the check ended/);
  });
});
