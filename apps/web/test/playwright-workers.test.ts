import { execFileSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, relative, resolve } from 'node:path';
import type { PlaywrightTestConfig } from '@playwright/test';
import { afterEach, describe, expect, it, vi } from 'vitest';

/* A part of a test run gets a share of its machine's cores, which its node names in HH_PART_CORES. On its own Playwright
   takes half of all the machine's cores, so one browser part held all 16 of a machine and heated its disk (#2291): every
   config takes half of the part's share instead, as Playwright does of a whole machine, and at least one. */
/* Vite, which loads the configs here, turns a config's `new URL(path, import.meta.url)` into a web address. The folder it
   names is no limit, so here it is read as a path. */
vi.mock('node:url', async original => {
  const url = await original<typeof import('node:url')>();
  return { ...url, fileURLToPath: (href: string | URL) => new url.URL(String(href)).pathname };
});
const WEB = resolve(__dirname, '..');
const filesUnder = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap(entry => (entry.isDirectory() ? (entry.name === 'results' ? [] : filesUnder(join(dir, entry.name))) : [join(dir, entry.name)]));
const CONFIGS = ['playwright.config.ts', ...filesUnder(join(WEB, 'e2e')).filter(path => path.endsWith('.config.ts')).map(path => relative(WEB, path))];

/* The workers a config takes with the part's cores named so, or none named; loaded anew each time, as a part loads it. */
async function workersOf(path: string, cores: string): Promise<number | string | undefined> {
  vi.resetModules();
  vi.stubEnv('HH_PART_CORES', cores);
  return ((await import(/* @vite-ignore */ join(WEB, path))) as { default: PlaywrightTestConfig }).default.workers;
}
afterEach(() => {
  vi.unstubAllEnvs();
});

/* The configs that name two workers of their own, which they keep outside a part, as before (#2291). */
const OWN_TWO = ['canvas-mirror', 'cut-halo', 'machine-percent', 'map-mirror', 'map-zoom-label', 'status-plates', 'version-mark', 'whole-text'];

/* The workers Playwright itself runs a config with in a part of so many cores, with what its command line adds: listing the
   tests loads the config and starts no browser or web server, and the JSON report names the workers. */
const CLI = createRequire(import.meta.url).resolve('@playwright/test/cli');
function playwrightWorkers(path: string, cores: string, args: string[] = []): number {
  const report = execFileSync(process.execPath, [CLI, 'test', '-c', path, '--list', '--reporter=json', ...args], { cwd: WEB, env: { ...process.env, HH_PART_CORES: cores }, encoding: 'utf8' });
  return (JSON.parse(report) as { config: { workers: number } }).config.workers;
}

describe("the workers of the web app's browser tests", () => {
  it('are half the cores of the part, and at least one', async () => {
    expect(await workersOf('playwright.config.ts', '5')).toBe(2);
    expect(await workersOf('playwright.config.ts', '1')).toBe(1);
  });

  /* A count named wrong is still a part: the least, never Playwright's half of the whole machine. */
  it.each(['0', '-1', '2.5', 'abc', '50%', '0x10', '1e3', '9007199254740993'])('are one in a part whose cores are named %s', async cores => {
    expect(await workersOf('playwright.config.ts', cores)).toBe(1);
    expect(await workersOf('e2e/canvas-mirror.config.ts', cores)).toBe(1);
  });

  it("are Playwright's own outside a part", async () => {
    expect(await workersOf('playwright.config.ts', '')).toBeUndefined();
  });

  it.each(OWN_TWO)('are the two e2e/%s.config.ts names outside a part', async name => {
    expect(await workersOf(`e2e/${name}.config.ts`, '')).toBe(2);
  });

  /* A command that names its workers is followed over the part's share, as Playwright follows its command line over a config. */
  it('are the ones a command names, over the share of the part', () => {
    expect(playwrightWorkers('e2e/canvas-mirror.config.ts', '2')).toBe(1);
    expect(playwrightWorkers('e2e/canvas-mirror.config.ts', '2', ['--workers=3'])).toBe(3);
    expect(playwrightWorkers('e2e/desktop-room.config.ts', '2', ['--workers=3'])).toBe(3);
  });

  /* Also a config that names its own count, as two, keeps to half of a part of two cores. */
  it.each(CONFIGS)('stay within the part in %s', async path => {
    for (const [cores, most] of [['4', 2], ['2', 1]] as const) {
      const workers = await workersOf(path, cores);
      expect(typeof workers === 'number' && workers >= 1 && workers <= most, `workers ${String(workers)} of ${cores} cores`).toBe(true);
    }
  });
});
