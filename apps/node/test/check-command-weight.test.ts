import { EventEmitter } from 'node:events';
import type { ServerResponse } from 'node:http';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { CheckClient } from '../src/check-client.js';
import { configureCheckCommands, serveCheckCommand, type CheckCommandGuard } from '../src/check-command-runner.js';
import { setCheckClient } from '../src/check-queue.js';
import type { AgentCommandVerdict } from '../src/command-guard.js';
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
  client.refuse(null, SPENT);
  setCheckClient(client);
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
