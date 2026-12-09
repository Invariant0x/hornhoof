import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { browsersDir, ensureRepoBrowser, prepareBrowser, shareTree, startupBrowserCheck, type CommandRunner } from '../src/browser.js';
import { FIRST_UID, secureNode } from '../src/isolation.js';

/* No test here runs as root, so ownership is played: on a node that runs as root every file reads as root's but the
   paths named foreign, and an owner changes only on the record, or for real on the record where a test says it sticks. */
const owners = vi.hoisted(() => ({ asRoot: false, sticks: false, foreign: new Set<string>(), otherGroup: new Set<string>(), chowned: [] as string[], steps: [] as string[] }));
const programs = vi.hoisted(() => ({ calls: [] as { bin: string; args: string[]; user: unknown }[], fake: null as null | ((args: string[], env: NodeJS.ProcessEnv) => void) }));

vi.mock('node:fs', async importOriginal => {
  const fs = await importOriginal<typeof import('node:fs')>();
  const played = <T extends { uid: number; gid: number }>(stat: T, path: string): T =>
    Object.assign(stat, { uid: owners.foreign.has(path) ? FIRST_UID : 0, gid: owners.otherGroup.has(path) ? FIRST_UID : 0 });
  /* A tree changes hands through the folders the walk holds open (#2459): it names an entry /proc/self/fd/<fd>/<name> and
     changes the owner of a file it holds by its fd. The record keeps the path that entry has in the tree. */
  const named = (path: string): string => {
    const held = /^\/proc\/self\/fd\/(\d+)(\/.*)?$/.exec(path);
    return held ? fs.readlinkSync(`/proc/self/fd/${held[1]}`) + (held[2] ?? '') : path;
  };
  const chown = (path: string, uid: number, gid: number) => {
    owners.chowned.push(`${path} ${uid}:${gid}`);
    owners.steps.push(`chown ${path}`);
    if (!owners.sticks) return;
    owners.foreign.delete(path);
    owners.otherGroup.delete(path);
  };
  return {
    ...fs,
    lchownSync: (path: string, uid: number, gid: number) => { chown(named(path), uid, gid); },
    fchownSync: (fd: number, uid: number, gid: number) => { chown(named(`/proc/self/fd/${fd}`), uid, gid); },
    fstatSync: (fd: number) => (owners.asRoot ? played(fs.fstatSync(fd), named(`/proc/self/fd/${fd}`)) : fs.fstatSync(fd)),
    chmodSync: (path: string, mode: number) => {
      owners.steps.push(`chmod ${path}`);
      fs.chmodSync(path, mode);
    },
    lstatSync: (path: string, options?: { throwIfNoEntry?: boolean }) => {
      const stat = fs.lstatSync(path, options as { throwIfNoEntry: false });
      return stat && owners.asRoot ? played(stat, named(path)) : stat;
    },
    statSync: (path: string) => (owners.asRoot ? played(fs.statSync(path), path) : fs.statSync(path)),
    readdirSync: (path: string, options?: { recursive: true }) => {
      owners.steps.push(`read ${named(path)}`);
      return fs.readdirSync(path, options);
    },
  };
});

vi.mock('../src/providers/process.js', async importOriginal => ({
  ...(await importOriginal<typeof import('../src/providers/process.js')>()),
  runProgram: async ({ bin, args, env, user }: { bin: string; args: string[]; env: NodeJS.ProcessEnv; user?: unknown }) => {
    programs.calls.push({ bin, args, user });
    programs.fake?.(args, env);
    return { code: 0, output: '130.0.1\n', timedOut: false };
  },
}));

const LOCKED = '1.65.0';
const REVISION = '1260';
const FOLDERS = ['chromium-1260', 'chromium_headless_shell-1260', 'ffmpeg-1999'];
const testUser = { uid: FIRST_UID - 1, gid: FIRST_UID - 1 };

const temps: string[] = [];
const temp = (prefix = 'hh-root-') => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
};

function playwrightPackage(prefix: string): string {
  const pkg = join(prefix, 'node_modules', 'playwright');
  const core = join(pkg, 'node_modules', 'playwright-core');
  mkdirSync(core, { recursive: true });
  writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: 'playwright', version: LOCKED }));
  writeFileSync(join(pkg, 'cli.js'), '');
  writeFileSync(join(core, 'browsers.json'), JSON.stringify({ browsers: [{ name: 'chromium', revision: REVISION }, { name: 'chromium-headless-shell', revision: REVISION }, { name: 'ffmpeg', revision: '1999' }] }));
  return pkg;
}

function installed(base: string, folders = FOLDERS): void {
  for (const folder of folders) {
    mkdirSync(join(base, folder), { recursive: true });
    writeFileSync(join(base, folder, 'INSTALLATION_COMPLETE'), '');
  }
}

/* A seed every user can read, so its folders are linked. */
function openSeed(): string {
  const seedDir = temp('hh-root-seed-');
  installed(seedDir);
  chmodSync(seedDir, 0o755);
  for (const folder of FOLDERS) {
    chmodSync(join(seedDir, folder), 0o755);
    chmodSync(join(seedDir, folder, 'INSTALLATION_COMPLETE'), 0o644);
  }
  return seedDir;
}

function lockedRepo(): string {
  const repo = temp('hh-root-repo-');
  writeFileSync(join(repo, 'package-lock.json'), JSON.stringify({ packages: { 'node_modules/@playwright/test': { version: LOCKED } } }));
  return repo;
}

/* What npm and Playwright's installer leave, the way they leave it. */
const installs: CommandRunner = async (bin, args, env, user) => {
  programs.calls.push({ bin, args, user });
  programs.fake?.(args, env);
  return { code: 0, output: '', timedOut: false };
};

const leavesWhatItInstalls = (args: string[], env: NodeJS.ProcessEnv) => {
  if (args.includes('--prefix')) playwrightPackage(args[args.indexOf('--prefix') + 1]!);
  else if (args[1] === 'install') installed(env.PLAYWRIGHT_BROWSERS_PATH!);
};

const underBrowsers = (dir: string) => owners.chowned.filter(call => call.startsWith(browsersDir(dir)));

beforeEach(() => {
  owners.asRoot = false;
  owners.sticks = false;
  owners.foreign.clear();
  owners.otherGroup.clear();
  owners.chowned.length = 0;
  owners.steps.length = 0;
  programs.calls.length = 0;
  programs.fake = leavesWhatItInstalls;
});

afterEach(() => {
  vi.restoreAllMocks();
  for (const dir of temps.splice(0)) rmSync(dir, { recursive: true, force: true });
});

describe('who holds the shared browsers', () => {
  it('never hands them to the user of a test run or an agent, who only checks that Chromium starts', async () => {
    const dir = temp();
    await ensureRepoBrowser(dir, lockedRepo(), testUser);
    expect(underBrowsers(dir)).toEqual([]);
    const npm = programs.calls.find(c => c.bin === 'npm')!;
    const download = programs.calls.find(c => c.args[1] === 'install')!;
    const launch = programs.calls.find(c => c.args[0] === '-e')!;
    expect(npm.user ?? null).toBeNull();
    expect(download.user ?? null).toBeNull();
    expect(launch.user).toEqual(testUser);
  });

  it('keeps to that at the start of a node too, with the package the workspace names', async () => {
    const dir = temp();
    const clone = join(dir, 'work', 'agents', 'agent-1', 'shop');
    mkdirSync(clone, { recursive: true });
    writeFileSync(join(clone, 'package-lock.json'), JSON.stringify({ packages: { 'node_modules/@playwright/test': { version: LOCKED } } }));
    expect(await startupBrowserCheck(dir, testUser)).toBeNull();
    expect(underBrowsers(dir)).toEqual([]);
    expect(programs.calls.filter(c => c.args[0] !== '-e').map(c => c.user ?? null)).toEqual([
      testUser, testUser, testUser, testUser, testUser, testUser, testUser, testUser, testUser, null, null,
    ]);
    expect(programs.calls.slice(0, 9).map(({ bin, args }) => [bin, args])).toEqual([
      ['unzip', ['-v']], ['zip', ['-v']], ['gh', ['--version']], ['shellcheck', ['--version']], ['/usr/bin/time', ['--version']],
      ['strings', ['--version']], ['patch', ['--version']], ['ss', ['--version']], ['objdump', ['--version']],
    ]);
    expect(programs.calls.find(c => c.bin === 'unzip')).toMatchObject({ args: ['-v'], user: testUser });
    expect(programs.calls.find(c => c.args[0] === '-e')!.user).toEqual(testUser);
  });

  it('gives all it installed to root on a node that runs as root, with nobody else as owner', async () => {
    const dir = temp();
    const madeBy = (args: string[], env: NodeJS.ProcessEnv) => {
      leavesWhatItInstalls(args, env);
      if (args.includes('--prefix')) owners.foreign.add(join(args[args.indexOf('--prefix') + 1]!, 'node_modules', 'playwright', 'cli.js'));
      else owners.foreign.add(join(env.PLAYWRIGHT_BROWSERS_PATH!, 'chromium-1260'));
    };
    programs.fake = madeBy;
    owners.asRoot = true;
    const done = await prepareBrowser({ dir, repoDir: lockedRepo(), seedDir: temp('hh-root-seed-'), globalPlaywrightDir: temp('hh-root-global-'), isRoot: true, runCommand: installs });
    expect(done).toMatchObject({ status: 'ready', downloaded: true });
    const target = browsersDir(dir);
    expect(owners.chowned).toEqual(expect.arrayContaining([`${join(target, '.playwright', LOCKED, 'node_modules', 'playwright', 'cli.js')} 0:0`, `${join(target, 'chromium-1260')} 0:0`]));
    expect(owners.chowned.every(call => call.endsWith(' 0:0'))).toBe(true);
    expect(programs.calls.map(c => c.user ?? null)).toEqual([null, null]);
  });

  it('runs nothing of a repository as root: the package comes from its own cache even when the repository holds the same version', async () => {
    const dir = temp();
    const repo = lockedRepo();
    playwrightPackage(repo);
    owners.asRoot = true;
    const done = await prepareBrowser({ dir, repoDir: repo, seedDir: temp('hh-root-seed-'), globalPlaywrightDir: temp('hh-root-global-'), isRoot: true, runCommand: installs });
    const cached = join(browsersDir(dir), '.playwright', LOCKED, 'node_modules', 'playwright');
    expect(done).toEqual({ status: 'ready', version: LOCKED, playwrightDir: cached, downloaded: true });
    expect(programs.calls.map(c => c.args[1] === 'install' ? c.args[0] : c.bin)).toEqual(['npm', join(cached, 'cli.js')]);
  });

  it("takes the image's package over the repository's on a node that runs as root", async () => {
    const dir = temp();
    const repo = lockedRepo();
    playwrightPackage(repo);
    const global = playwrightPackage(temp('hh-root-global-'));
    owners.asRoot = true;
    const done = await prepareBrowser({ dir, repoDir: repo, seedDir: temp('hh-root-seed-'), globalPlaywrightDir: global, isRoot: true, runCommand: installs });
    expect(done).toMatchObject({ status: 'ready', playwrightDir: global });
    expect(programs.calls.map(c => c.args[0])).toEqual([join(global, 'cli.js')]);
  });

  it('takes a package of the repository where no root is at stake, as a node of its own user runs everything as that user', async () => {
    const dir = temp();
    const repo = lockedRepo();
    const own = playwrightPackage(repo);
    const done = await prepareBrowser({ dir, repoDir: repo, seedDir: temp('hh-root-seed-'), globalPlaywrightDir: temp('hh-root-global-'), isRoot: false, runCommand: installs });
    expect(done).toMatchObject({ status: 'ready', playwrightDir: own });
  });
});

describe('what a node that runs as root does not trust', () => {
  const ready = (dir: string, seedDir: string, globalPlaywrightDir: string) =>
    prepareBrowser({ dir, repoDir: lockedRepo(), seedDir, globalPlaywrightDir, isRoot: true, runCommand: installs });

  it('installs a cached package again when any of it is not root\'s, instead of making it root\'s', async () => {
    const dir = temp();
    const prefix = join(browsersDir(dir), '.playwright', LOCKED);
    const cli = join(playwrightPackage(prefix), 'cli.js');
    writeFileSync(cli, 'planted');
    owners.asRoot = true;
    owners.foreign.add(cli);
    const seedDir = temp('hh-root-seed-');
    installed(seedDir);
    /* What npm writes is root's. */
    programs.fake = (args, env) => {
      owners.foreign.clear();
      leavesWhatItInstalls(args, env);
    };
    await ready(dir, seedDir, temp('hh-root-global-'));
    expect(programs.calls.map(c => c.bin)).toEqual(['npm']);
    expect(readFileSync(cli, 'utf8')).toBe('');
    expect(underBrowsers(dir).filter(call => call.startsWith(cli))).toEqual([]);
  });

  it('shares what npm installed at once when the browsers need no download', async () => {
    const dir = temp();
    const seedDir = openSeed();
    const madeBy = (args: string[], env: NodeJS.ProcessEnv) => {
      leavesWhatItInstalls(args, env);
      const pkg = join(args[args.indexOf('--prefix') + 1]!, 'node_modules', 'playwright');
      chmodSync(join(pkg, 'cli.js'), 0o600);
      owners.foreign.add(join(pkg, 'cli.js'));
    };
    programs.fake = madeBy;
    owners.asRoot = true;
    await expect(ready(dir, seedDir, temp('hh-root-global-'))).resolves.toMatchObject({ status: 'ready', downloaded: false });
    const cli = join(browsersDir(dir), '.playwright', LOCKED, 'node_modules', 'playwright', 'cli.js');
    expect(statSync(cli).mode & 0o777).toBe(0o644);
    expect(owners.chowned).toEqual([`${cli} 0:0`]);
  });

  it('keeps a cached package that is all root\'s, and installs nothing', async () => {
    const dir = temp();
    const pkg = playwrightPackage(join(browsersDir(dir), '.playwright', LOCKED));
    const seedDir = temp('hh-root-seed-');
    installed(seedDir);
    owners.asRoot = true;
    await expect(ready(dir, seedDir, temp('hh-root-global-'))).resolves.toEqual({ status: 'ready', version: LOCKED, playwrightDir: pkg, downloaded: false });
    expect(programs.calls).toEqual([]);
  });

  it.each([['owner', owners.foreign], ['group', owners.otherGroup]])('drops a browser folder with a file of another %s, and takes it from the image again', async (_, marks) => {
    const dir = temp();
    const target = browsersDir(dir);
    installed(target, ['chromium-1260']);
    writeFileSync(join(target, 'chromium-1260', 'chrome'), 'planted');
    const global = playwrightPackage(temp('hh-root-global-'));
    const seedDir = openSeed();
    owners.asRoot = true;
    marks.add(join(target, 'chromium-1260', 'chrome'));
    await ready(dir, seedDir, global);
    expect(lstatSync(join(target, 'chromium-1260')).isSymbolicLink()).toBe(true);
    expect(existsSync(join(target, 'chromium-1260', 'chrome'))).toBe(false);
    expect(underBrowsers(dir).filter(call => call.includes('chrome'))).toEqual([]);
  });

  it('drops a link to the image that is not root\'s, as anyone else could have left it there', async () => {
    const dir = temp();
    const target = browsersDir(dir);
    mkdirSync(target, { recursive: true });
    const seedDir = openSeed();
    const link = join(target, 'chromium-1260');
    symlinkSync(join(seedDir, 'chromium-1260'), link);
    owners.asRoot = true;
    owners.foreign.add(link);
    await ready(dir, seedDir, playwrightPackage(temp('hh-root-global-')));
    expect(readlinkSync(link)).toBe(join(seedDir, 'chromium-1260'));
    /* Made anew, by root: the record shows no owner handed on it. */
    expect(underBrowsers(dir).filter(call => call.startsWith(link))).toEqual([]);
  });

  it('drops all an agent or a test run left at the start of a node, once it took the folder back, and hands none of it to root', async () => {
    const dir = temp();
    const target = browsersDir(dir);
    const cli = join(playwrightPackage(join(target, '.playwright', LOCKED)), 'cli.js');
    writeFileSync(cli, 'planted');
    installed(target, ['chromium-1260']);
    writeFileSync(join(target, 'chromium-1260', 'chrome'), 'planted');
    writeFileSync(join(target, 'stray'), 'planted');
    const theirs = (readdirSync(target, { recursive: true }) as string[]).map(entry => join(target, entry));
    owners.asRoot = true;
    owners.sticks = true;
    for (const path of [target, ...theirs]) owners.foreign.add(path);
    secureNode(dir, { uid: 1000, gid: 1000 });
    /* What npm writes is root's. */
    programs.fake = (args, env) => {
      owners.foreign.clear();
      leavesWhatItInstalls(args, env);
    };
    await ready(dir, openSeed(), temp('hh-root-global-'));
    expect(programs.calls.map(c => c.bin)).toEqual(['npm']);
    expect(readFileSync(cli, 'utf8')).toBe('');
    expect(lstatSync(join(target, 'chromium-1260')).isSymbolicLink()).toBe(true);
    expect(existsSync(join(target, 'stray'))).toBe(false);
    /* Only the two folders that hold the rest. */
    expect(new Set(underBrowsers(dir))).toEqual(new Set([`${target} 0:0`, `${join(target, '.playwright')} 0:0`]));
  });

  it('closes a folder to whoever held it before it looks inside, so nothing is added behind its back and made root\'s after', async () => {
    const dir = temp();
    const target = browsersDir(dir);
    const packages = join(target, '.playwright');
    playwrightPackage(join(packages, LOCKED));
    chmodSync(target, 0o777);
    chmodSync(packages, 0o777);
    const seedDir = openSeed();
    owners.asRoot = true;
    for (const path of [target, packages]) owners.foreign.add(path);
    const global = playwrightPackage(temp('hh-root-global-'));
    owners.steps.length = 0;
    await ready(dir, seedDir, global);
    for (const path of [target, packages]) {
      for (const step of ['chown', 'chmod']) {
        expect(owners.steps.indexOf(`${step} ${path}`)).toBeGreaterThanOrEqual(0);
        expect(owners.steps.indexOf(`${step} ${path}`)).toBeLessThan(owners.steps.indexOf(`read ${path}`));
      }
      expect(statSync(path).mode & 0o777).toBe(0o755);
    }
  });

  it('takes the shared folder itself back from whoever holds it', () => {
    const dir = temp();
    const target = browsersDir(dir);
    installed(target, ['chromium-1260']);
    owners.asRoot = true;
    owners.foreign.add(target);
    shareTree(target, true);
    expect(owners.chowned).toEqual([`${target} 0:0`]);
  });

  it('goes by the user the node really runs as, wherever nobody says otherwise', async () => {
    vi.spyOn(process, 'getuid').mockReturnValue(0);
    const dir = temp();
    const target = browsersDir(dir);
    installed(target, ['chromium-1260']);
    const repo = lockedRepo();
    playwrightPackage(repo);
    owners.asRoot = true;
    owners.foreign.add(target);
    await ensureRepoBrowser(dir, repo, testUser);
    /* The record never takes the owner off: each walk changes it again. */
    expect(new Set(underBrowsers(dir))).toEqual(new Set([`${target} 0:0`]));
    expect(programs.calls.map(c => c.bin)[0]).toBe('npm');
    owners.chowned.length = 0;
    shareTree(target);
    expect(owners.chowned).toEqual([`${target} 0:0`]);
  });

  it('asks for no owner at all on a node that does not run as root', () => {
    const dir = temp();
    const target = browsersDir(dir);
    installed(target, ['chromium-1260']);
    shareTree(target, false);
    expect(owners.chowned).toEqual([]);
  });
});
