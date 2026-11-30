import { readdirSync } from 'node:fs';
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

describe("the workers of the web app's browser tests", () => {
  it('are half the cores of the part, and at least one', async () => {
    expect(await workersOf('playwright.config.ts', '5')).toBe(2);
    expect(await workersOf('playwright.config.ts', '1')).toBe(1);
  });

  it("are Playwright's own outside a part", async () => {
    expect(await workersOf('playwright.config.ts', '')).toBeUndefined();
  });

  /* Also a config that names its own count, as two, keeps to half of a part of two cores. */
  it.each(CONFIGS)('stay within the part in %s', async path => {
    for (const [cores, most] of [['4', 2], ['2', 1]] as const) {
      const workers = await workersOf(path, cores);
      expect(typeof workers === 'number' && workers >= 1 && workers <= most, `workers ${String(workers)} of ${cores} cores`).toBe(true);
    }
  });
});
