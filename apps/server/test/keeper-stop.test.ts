import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type * as Age from 'age-encryption';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { loadConfig } from '../src/config.js';
import { AGE_KEY_FILE } from '../src/modules/keeper/age-key.js';
import { Keeper } from '../src/modules/keeper/keeper.js';
import { Measures } from '../src/modules/keeper/measures.js';
import { WorkerKeeper, type WorkerKeeperOptions } from '../src/modules/keeper/worker.js';
import { fakeLease } from './fake-lease.js';
import { heldStep, holdFileStep } from './held-step.js';
import { TEST_SECRET } from './helpers.js';

/* What a keeper's backup key is made after: nothing, unless a test holds it. */
const keygen = vi.hoisted(() => ({ before: (): Promise<void> => Promise.resolve() }));
vi.mock('age-encryption', async importOriginal => {
  const real = await importOriginal<typeof Age>();
  return { ...real, generateX25519Identity: async () => (await keygen.before(), real.generateX25519Identity()) };
});

const MACHINE = 'a0'.repeat(16);
const HOUR_MS = 3_600_000;

afterEach(() => {
  vi.restoreAllMocks();
  keygen.before = () => Promise.resolve();
});

function folder(): string {
  const dir = mkdtempSync(join(tmpdir(), 'hh-keeper-stop-'));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/* A keeper that leads alone, on folders of its own; no round of its own comes in a test. */
async function dataKeeper(dir: string, measures?: Measures) {
  const app = http.createServer((_req, res) => res.writeHead(404).end());
  await new Promise<void>(resolve => app.listen(0, '127.0.0.1', resolve));
  onTestFinished(() => void app.close());
  const keeper = new Keeper({
    config: loadConfig({ HORNHOOF_SECRET: TEST_SECRET, HORNHOOF_CONTROL_DIR: folder(), HORNHOOF_MACHINE_ID: MACHINE, ACME_DIRECTORY: 'off' }),
    db: null,
    lease: fakeLease(),
    app: { host: '127.0.0.1', port: (app.address() as AddressInfo).port },
    frontHost: null,
    log: () => undefined,
    host: '127.0.0.1',
    ports: { front: 0, linkHttp: 0, linkTls: 0 },
    dir,
    everyMs: HOUR_MS,
    linkEveryMs: HOUR_MS,
    reportEveryMs: HOUR_MS,
    backupsEveryMs: HOUR_MS,
    computer: { openEveryMs: HOUR_MS, closedEveryMs: HOUR_MS },
    throughput: { start: () => undefined, stop: () => undefined, best: () => ({}) },
    measures,
  });
  await keeper.start();
  return keeper;
}

/* A worker's keeper that reaches no machine of the company. */
async function workerKeeper(dir: string, over: Partial<WorkerKeeperOptions> = {}) {
  const keeper = new WorkerKeeper({
    config: {
      machineId: MACHINE, joinServer: 'http://127.0.0.1:9', ticket: null, controlDir: folder(), dir, commit: 'w0rker',
      ports: { web: 18081, peer: null }, addresses: [], ownerKey: null, hostOs: 'linux', survivorMs: HOUR_MS,
    },
    frontHost: null,
    host: '127.0.0.1',
    ports: { front: 0 },
    log: () => undefined,
    lookEveryMs: HOUR_MS,
    viewEveryMs: HOUR_MS,
    reportEveryMs: HOUR_MS,
    computer: { openEveryMs: HOUR_MS, closedEveryMs: HOUR_MS },
    ...over,
  });
  await keeper.start();
  return keeper;
}

/* Stops the keeper and gives it the event loop long enough to end everything no held step keeps it from. */
async function stopping(keeper: { stop(): Promise<void> }) {
  let ended = false;
  const done = keeper.stop().then(() => void (ended = true));
  for (let turn = 0; turn < 1000 && !ended; turn++) await new Promise<void>(resolve => setImmediate(resolve));
  return { ended, done };
}

const keepers = [
  { name: 'the keeper that leads', measuring: (dir: string) => dataKeeper(dir, new Measures({ dir, sampleMs: 1 })), plain: dataKeeper },
  { name: "a worker's keeper", measuring: (dir: string) => workerKeeper(dir, { sampleMs: 1 }), plain: workerKeeper },
];

describe.each(keepers)('stopping $name', ({ measuring, plain }) => {
  it('ends only once the write a disk measure has under way into its folder has ended', async () => {
    const write = await holdFileStep('sync');
    const keeper = await measuring(folder());
    await write.reached;
    const stop = await stopping(keeper);
    expect(stop.ended).toBe(false);
    write.release();
    await stop.done;
  });

  it('ends only once the backup key it is making is written into its folder', async () => {
    const key = heldStep();
    keygen.before = key.pass;
    const dir = folder();
    const keeper = await plain(dir);
    await key.reached;
    const stop = await stopping(keeper);
    expect(stop.ended).toBe(false);
    key.release();
    await stop.done;
    expect(existsSync(join(dir, AGE_KEY_FILE))).toBe(true);
  });
});
