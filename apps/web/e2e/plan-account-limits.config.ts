/// <reference types="node" />
import { fileURLToPath } from 'node:url';
import { defineConfig } from '@playwright/test';
import { browserPort } from './browser-port';
import { partWorkers } from './part-workers';

/* The quota of each account of a Codex plan on its card (#2149), in all three engines, on prepared browser executables and a
   Vite server of this checkout; Chromium leaves the pictures for Design. Workers inherit the runner's chosen port. */
process.env.HORNHOOF_BROWSER_PORT ??= String(browserPort(process.pid, 4600));
const port = process.env.HORNHOOF_BROWSER_PORT;
const origin = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: '.',
  testMatch: 'plan-account-limits.spec.ts',
  outputDir: 'results/plan-account-limits',
  forbidOnly: Boolean(process.env.CI),
  workers: partWorkers(),
  retries: 0,
  reporter: process.env.HH_TEST_REPORT ? [['list'], ['./file-report.ts']] : 'list',
  timeout: 0,
  expect: { timeout: 0 },
  use: { baseURL: origin, actionTimeout: 0, navigationTimeout: 0, reducedMotion: 'reduce', timezoneId: 'UTC', trace: { mode: 'retain-on-failure', screenshots: false } },
  projects: [
    { name: 'plan-account-limits-chromium', use: { browserName: 'chromium' } },
    { name: 'plan-account-limits-firefox', use: { browserName: 'firefox' } },
    { name: 'plan-account-limits-webkit', use: { browserName: 'webkit' } },
  ],
  webServer: {
    command: `vite --mode browser-test --host 127.0.0.1 --port ${port} --strictPort`,
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    url: origin,
    reuseExistingServer: false,
  },
});
