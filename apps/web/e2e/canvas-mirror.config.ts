/// <reference types="node" />
import { fileURLToPath } from 'node:url';
import { defineConfig } from '@playwright/test';
import { browserPort } from './browser-port';
import { partWorkers } from './part-workers';

/* The zoom and the bars beside it on the department, tree and tracker canvases, mirrored right to left (#1658), in Chromium,
   Firefox and WebKit, with prepared browser executables, on a Vite server of this checkout. Workers inherit the runner's
   chosen port instead of recomputing it from their own PID. */
process.env.HORNHOOF_BROWSER_PORT ??= String(browserPort(process.pid, 4840));
const port = process.env.HORNHOOF_BROWSER_PORT;
const origin = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: '.',
  testMatch: 'canvas-mirror.spec.ts',
  outputDir: 'results/canvas-mirror',
  forbidOnly: Boolean(process.env.CI),
  workers: partWorkers(2),
  retries: 0,
  timeout: 0,
  reporter: process.env.HH_TEST_REPORT ? [['list'], ['./file-report.ts']] : 'list',
  /* A test, its expectations, actions and navigation have no limit (0): only the run's own limit ends a hang (note #59). */
  expect: { timeout: 0 },
  use: {
    baseURL: origin,
    actionTimeout: 0,
    navigationTimeout: 0,
    reducedMotion: 'reduce',
    timezoneId: 'UTC',
    trace: { mode: 'retain-on-failure', screenshots: false },
  },
  projects: [
    { name: 'canvas-chromium', use: { browserName: 'chromium' } },
    { name: 'canvas-firefox', use: { browserName: 'firefox' } },
    { name: 'canvas-webkit', use: { browserName: 'webkit' } },
  ],
  webServer: {
    command: `vite --mode browser-test --host 127.0.0.1 --port ${port} --strictPort`,
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    url: origin,
    reuseExistingServer: false,
  },
});
