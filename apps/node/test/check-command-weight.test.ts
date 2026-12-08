import { EventEmitter } from 'node:events';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import type { ServerResponse } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { CheckClient } from '../src/check-client.js';
import { configureCheckCommands, serveCheckCommand, type CheckCommandGuard } from '../src/check-command-runner.js';
import { setCheckClient, suspendCheckSlots } from '../src/check-queue.js';
import { classifyAgentCommand, type AgentCommandVerdict } from '../src/command-guard.js';
import { eventually } from '../../../test-support/eventually.mjs';

/* What an agent's own check weighs on the machine's disk budget (#2374): a spent budget holds back every check but one of
   test files the agent names, or a screenshot, whether it comes through hh-check or waits in the agent's shell. */

const { assertGroup, clean, processOf } = vi.hoisted(() => ({ assertGroup: vi.fn(), clean: vi.fn(), processOf: vi.fn() }));
vi.mock('../src/check-group.js', () => ({ assertCheckGroup: assertGroup, checkGroupMembers: vi.fn(), signalCheckGroup: vi.fn(), cleanCheckGroup: clean, checkGroupProcess: processOf }));
const KEY = '10000000-0000-4000-8000-000000000031';
const GROUP = { pid: 4343, started: '100' };
const SPENT = "Hornhoof's disk budget on this machine is spent.";
const request = (command: string[], wait: boolean) => Buffer.from(JSON.stringify({ command, cwd: '/tmp', env: {}, ...(wait ? { wait: true, group: GROUP } : {}) }));
const said = (verdicts: Record<string, AgentCommandVerdict>): CheckCommandGuard => async (_key, input) => verdicts[[...input.command].join(' ')] ?? { allow: true, kind: 'ordinary', coverage: 'opaque' };

beforeEach(() => {
  assertGroup.mockResolvedValue(undefined);
  processOf.mockResolvedValue(null);
  clean.mockResolvedValue(undefined);
});
afterEach(() => {
  setCheckClient(null);
  configureCheckCommands(null);
  vi.resetAllMocks();
});

function shell() {
  const frames: { type: string; message?: string }[] = [];
  const res = Object.assign(new EventEmitter(), {
    destroyed: false,
    writableEnded: false,
    writeHead() { return res; },
    write(text: string) { frames.push(JSON.parse(text) as { type: string }); return true; },
    end() { res.writableEnded = true; },
  });
  return { res: res as unknown as ServerResponse, frames };
}
/* A machine whose budget is spent: heavy checks wait, light ones go. */
function spentBudget() {
  const client = new CheckClient(frame => {
    if (frame.type === 'check.acquire') queueMicrotask(() => client.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
    return true;
  });
  client.online(true);
  client.hold([{ reason: SPENT, holds: 'budget' }]);
  setCheckClient(client);
  return client;
}

it.each([
  ['a build', ['npm', 'run', 'build']],
  ['an install', ['npm', 'ci']],
  ['a run of types', ['tsc', '--noEmit']],
])('holds back %s an agent runs through hh-check while the budget is spent', async (_what, command) => {
  configureCheckCommands({ uid: 20000, gid: 20000 }, said({}));
  spentBudget();
  const s = shell();
  expect(await serveCheckCommand(KEY, request(command, false), new AbortController().signal, s.res)).toBe(false);
  expect(s.frames.at(-1)).toEqual({ type: 'error', message: SPENT });
});

it('holds back what waits in the shell unless it names its test files', async () => {
  configureCheckCommands({ uid: 20000, gid: 20000 }, said({ 'node vitest.mjs run a.test.ts': { allow: true, kind: 'test_files', coverage: 'recognized' }, 'node vitest.mjs run': { allow: false, code: 'whole_suite_local', category: 'test_scope' } }));
  spentBudget();
  const suite = shell();
  expect(await serveCheckCommand(KEY, request(['node', 'vitest.mjs', 'run'], true), new AbortController().signal, suite.res)).toBe(false);
  expect(suite.frames.at(-1), 'a whole suite is heavy').toEqual({ type: 'error', message: SPENT });
  const named = shell(), stop = new AbortController();
  const served = serveCheckCommand(KEY, request(['node', 'vitest.mjs', 'run', 'a.test.ts'], true), stop.signal, named.res);
  await eventually(() => named.frames.some(frame => frame.type === 'slot'));
  stop.abort();
  expect(await served).toBe(true);
});

/* Docker's disk short of what builds need but not of the few GB a light check needs (#2083), and the machine's budget spent
   (#2374), both at once: a run of types is light for the disk and goes on through the first, but keeps room in the budget
   and waits for the second; one named test file keeps no room and goes through both. */
it('refuses a run of types and lets one named test file through while the disk is short for builds and the budget is spent at once', async () => {
  configureCheckCommands({ uid: 20000, gid: 20000 }, said({ 'node vitest.mjs run a.test.ts': { allow: true, kind: 'test_files', coverage: 'recognized' } }));
  spentBudget();
  const SHORT = 'This machine is short of disk space: it has 6 of the 22 GB free that builds and browser runs wait for.';
  suspendCheckSlots(0, SHORT, 'heavy');
  suspendCheckSlots(-2, SPENT, 'budget');
  try {
    const build = shell();
    expect(await serveCheckCommand(KEY, request(['npm', 'run', 'build'], false), new AbortController().signal, build.res)).toBe(false);
    expect(build.frames.at(-1), 'a build waits for the disk first').toEqual({ type: 'error', message: SHORT });
    const types = shell();
    expect(await serveCheckCommand(KEY, request(['tsc', '--noEmit'], false), new AbortController().signal, types.res)).toBe(false);
    expect(types.frames.at(-1), 'a run of types is light for the disk and heavy for the budget').toEqual({ type: 'error', message: SPENT });
    const named = shell(), stop = new AbortController();
    const served = serveCheckCommand(KEY, request(['node', 'vitest.mjs', 'run', 'a.test.ts'], true), stop.signal, named.res);
    await eventually(() => named.frames.some(frame => frame.type === 'slot' || frame.type === 'error'));
    expect(named.frames.find(frame => frame.type === 'slot' || frame.type === 'error')?.type, 'one named test file goes through both').toBe('slot');
    stop.abort();
    expect(await served).toBe(true);
  } finally {
    suspendCheckSlots(0, null);
    suspendCheckSlots(-2, null);
  }
});

/* The real guard on a synthetic workspace: a test file named beside an install, a build, a program it cannot read or a
   download makes the whole command heavy, so it waits for the budget like the heavy step alone would. */
it.each([
  ['an install', 'vitest run test/a.test.ts && npm ci'],
  ['a build', 'vitest run test/a.test.ts; vite build'],
  ['a program the guard cannot read', 'vitest run test/a.test.ts | ./tools/program'],
  ['a download of a test runner', 'vitest run test/a.test.ts && npx vitest@1 run test/a.test.ts'],
])('holds back named test files sent with %s while the budget is spent', async (_what, script) => {
  const root = mkdtempSync(join(tmpdir(), 'hh-weight-'));
  try {
    for (const [path, text] of [['package.json', '{}'], ['test/a.test.ts', ''], ['node_modules/.bin/vitest', '#!/bin/sh\n'], ['tools/program', '#!/usr/bin/env python3\n']]) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
    configureCheckCommands({ uid: 20000, gid: 20000 }, (_key, input) => classifyAgentCommand({ ...input, workspaceRoot: root }));
    spentBudget();
    /* The first answer the check gets, a slot or a refusal; a slot is given up again at once. */
    const answer = async (line: string) => {
      const s = shell(), stop = new AbortController();
      const ask = Buffer.from(JSON.stringify({ command: ['bash', '-c', line], cwd: root, env: {}, wait: true, group: GROUP }));
      const served = serveCheckCommand(KEY, ask, stop.signal, s.res);
      await eventually(() => s.frames.some(frame => frame.type === 'slot' || frame.type === 'error'));
      stop.abort();
      await served;
      return s.frames.find(frame => frame.type === 'slot' || frame.type === 'error');
    };
    expect(await answer(script)).toEqual({ type: 'error', message: SPENT });
    expect((await answer('vitest run test/a.test.ts'))?.type, 'named test files alone stay light').toBe('slot');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
