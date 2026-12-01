/// <reference types="node" />
import { fileURLToPath } from 'node:url';
import { defineConfig } from '@playwright/test';
import { browserPort } from './browser-port';
import { partWorkers } from './part-workers';

/* The tracker in the three engines, with prepared browser executables, on a Vite server of this checkout. */
process.env.HORNHOOF_BROWSER_PORT ??= String(browserPort(process.pid, 4400));
const port = process.env.HORNHOOF_BROWSER_PORT;
const origin = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: '.',
  testMatch: ['tasks-board/tasks-board.spec.ts', 'tasks-board/people-waits.spec.ts', 'task-panel.spec.ts'],
  outputDir: 'results/tasks-board',
  forbidOnly: Boolean(process.env.CI),
  workers: partWorkers(),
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
    { name: 'tasks-chromium', use: { browserName: 'chromium' } },
    { name: 'tasks-firefox', use: { browserName: 'firefox' } },
    { name: 'tasks-webkit', use: { browserName: 'webkit' } },
  ],
  webServer: {
    command: `vite --mode browser-test --host 127.0.0.1 --port ${port} --strictPort`,
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    url: origin,
    reuseExistingServer: false,
  },
});
