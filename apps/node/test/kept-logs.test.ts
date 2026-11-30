import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import { afterEach, describe, expect, it, onTestFinished } from 'vitest';
import { KEPT_LOG_BYTES, keepLog, keptLogPart, keptLogs, pruneKeptLogs } from '../src/kept-logs.js';
import { command } from '../src/main.js';
import { nodeLog } from '../src/node-log.js';
import { writeState } from '../src/state.js';

/* #2298: before the updater replaces a node's container, the tail of that container's log is kept in the node's own volume,
   masked as the node's live log is, and the logs tool reads it there through the node. The clock is the test's: every
   call is given its time. */
const DAY = 24 * 3_600_000;
const T0 = Date.parse('2030-01-01T08:00:00.000Z');
const NAME = 'hornhoof-claude-1c07dac4';
const KEY = 'node-private-key-0123456789abcdef';

const folders: string[] = [];
function folder(): string {
  const dir = mkdtempSync(join(tmpdir(), 'hh-kept-logs-'));
  folders.push(dir);
  return join(dir, 'logs');
}

afterEach(() => {
  for (const dir of folders.splice(0)) rmSync(dir, { recursive: true, force: true });
});

describe("the log of a node's container the updater replaces", () => {
  it('keeps the last 10 MB of a longer log, from the start of a line to its last one', () => {
    const logs = folder();
    const line = (i: number) => `Node line ${String(i).padStart(7, '0')}: ${'x'.repeat(90)}`;
    const text = Array.from({ length: 120_000 }, (_, i) => line(i)).join('\n');
    expect(Buffer.byteLength(text)).toBeGreaterThan(KEPT_LOG_BYTES);

    const file = keepLog(logs, { container: NAME, text, secrets: [], now: T0 });

    const kept = readFileSync(file, 'utf8');
    expect(Buffer.byteLength(kept)).toBeLessThanOrEqual(KEPT_LOG_BYTES);
    expect(Buffer.byteLength(kept)).toBeGreaterThan(KEPT_LOG_BYTES - 200);
    expect(kept.startsWith('Node line ')).toBe(true);
    expect(kept.endsWith(line(119_999))).toBe(true);
  });

  it("hides the node's secrets and credentials with the very masks of its live log", () => {
    const logs = folder();
    const text = ['Node started.', `Node key ${KEY}`, 'Authorization: Bearer synthetic-bearer-value', 'key sk-ant-api03-synthetic-provider-key', '-----BEGIN PRIVATE KEY-----', 'synthetic-private-block', '-----END PRIVATE KEY-----', 'Node stopped.'].join('\n');

    const kept = readFileSync(keepLog(logs, { container: NAME, text, secrets: [KEY], now: T0 }), 'utf8');

    for (const value of [KEY, 'synthetic-bearer-value', 'sk-ant-api03-synthetic-provider-key', 'synthetic-private-block']) expect(kept).not.toContain(value);
    expect(kept).toBe(nodeLog(text, [KEY]));
  });

  it("keeps more than the live log's 80 lines", () => {
    const logs = folder();
    const lines = [...Array.from({ length: 500 }, (_, i) => `Node line ${i}.`), 'Node stopped.'];
    const kept = readFileSync(keepLog(logs, { container: NAME, text: lines.join('\n'), secrets: [], now: T0 }), 'utf8');
    expect(kept).toBe(lines.join('\n'));
  });

  it('is for root alone: a file only its owner reads, in a folder only its owner opens', () => {
    const logs = folder();
    const file = keepLog(logs, { container: NAME, text: 'Node started.', secrets: [], now: T0 });
    expect(statSync(file).mode & 0o777).toBe(0o600);
    expect(statSync(logs).mode & 0o777).toBe(0o700);
  });

  it('keeps the last 3 logs: a fourth pushes out the oldest', () => {
    const logs = folder();
    for (let i = 0; i < 4; i++) keepLog(logs, { container: NAME, text: `Log ${i}.`, secrets: [], now: T0 + i * DAY });

    expect(keptLogs(logs, T0 + 3 * DAY).map(log => log.at)).toEqual([3, 2, 1].map(i => new Date(T0 + i * DAY).toISOString()));
    expect(readdirSync(logs)).toHaveLength(3);
  });

  it('removes a log older than 7 days, and keeps one that is not', () => {
    const logs = folder();
    keepLog(logs, { container: NAME, text: 'Old.', secrets: [], now: T0 });
    keepLog(logs, { container: NAME, text: 'New.', secrets: [], now: T0 + DAY });

    pruneKeptLogs(logs, T0 + 7 * DAY);
    expect(keptLogs(logs, T0 + 7 * DAY)).toHaveLength(2);

    pruneKeptLogs(logs, T0 + 7 * DAY + 1);
    expect(readdirSync(logs)).toHaveLength(1);
    expect(keptLogs(logs, T0 + 7 * DAY + 1).map(log => log.container)).toEqual([NAME]);
    expect(keptLogPart(logs, { index: 1, now: T0 + 7 * DAY + 1 })?.text).toBe('New.');
  });

  it('gives a part of a kept log from its end, and the part before it, whole lines each', () => {
    const logs = folder();
    const lines = Array.from({ length: 1000 }, (_, i) => `Node line ${i}.`);
    keepLog(logs, { container: NAME, text: lines.join('\n'), secrets: [], now: T0 });

    const last = keptLogPart(logs, { index: 1, max: 1000, now: T0 })!;
    expect(last).toMatchObject({ container: NAME, at: new Date(T0).toISOString(), count: 1 });
    expect(Buffer.byteLength(last.text)).toBeLessThanOrEqual(1000);
    expect(last.text.endsWith('Node line 999.')).toBe(true);
    expect(last.text.startsWith('Node line ')).toBe(true);

    const before = keptLogPart(logs, { index: 1, before: last.from, max: 1000, now: T0 })!;
    expect(`${before.text}\n${last.text}`).toBe(lines.slice(-(before.text.split('\n').length + last.text.split('\n').length)).join('\n'));
    expect(keptLogPart(logs, { index: 2, now: T0 })).toBeNull();
  });

  it('gives a part that begins right at the start of a line from that line', () => {
    const logs = folder();
    keepLog(logs, { container: NAME, text: '0123\n4567\n89ab', secrets: [], now: T0 });
    expect(keptLogPart(logs, { index: 1, max: 9, now: T0 })).toMatchObject({ text: '4567\n89ab', from: 5 });
  });

  it('gives a line longer than a part from a whole character, and never half of one', () => {
    const logs = folder();
    keepLog(logs, { container: NAME, text: `x${'é'.repeat(20)}`, secrets: [], now: T0 });
    expect(keptLogPart(logs, { index: 1, max: 7, now: T0 })).toMatchObject({ text: 'ééé', from: 35 });
  });

  it('takes no container name that could lead out of its folder', () => {
    const logs = folder();
    for (const container of ['../node', 'a/b', '', 'x'.repeat(200)]) expect(() => keepLog(logs, { container, text: 'Log.', secrets: [], now: T0 })).toThrow();
  });
});

/* The updater pipes the old container's log into the node image's keep-log, with the node's volume as its data folder. */
describe('hornhoof-node keep-log', () => {
  function nodeFolder(): string {
    const dir = mkdtempSync(join(tmpdir(), 'hh-keep-log-'));
    folders.push(dir);
    writeState(dir, { server: 'http://127.0.0.1:1', subscriptionId: 's1', provider: 'claude', key: KEY });
    process.env.HORNHOOF_DATA = dir;
    onTestFinished(() => void delete process.env.HORNHOOF_DATA);
    return dir;
  }
  const io = (input: string) => {
    const stdin = new PassThrough();
    stdin.end(input);
    let said = '';
    const stderr = new PassThrough();
    stderr.on('data', chunk => (said += chunk));
    return { io: { stdin, stdout: new PassThrough(), stderr }, said: () => said };
  };

  it("keeps what comes on its input as the log of the container it names, in the node's folder, with the node's key hidden", async () => {
    const dir = nodeFolder();
    expect(await command(['keep-log', NAME], io(`Node started.\nNode key ${KEY}\nNode stopped.`).io)).toBe(0);
    const [log, ...more] = keptLogs(join(dir, 'logs'), Date.now());
    expect(more).toEqual([]);
    expect(log!.container).toBe(NAME);
    expect(readFileSync(log!.file, 'utf8')).toBe('Node started.\nNode key [hidden]\nNode stopped.');
  });

  it('keeps nothing for a name that is no container of its own, and says so', async () => {
    const dir = nodeFolder();
    const t = io('Node started.');
    expect(await command(['keep-log', '../escape'], t.io)).toBe(1);
    expect(t.said()).toContain('Could not keep');
    expect(keptLogs(join(dir, 'logs'), Date.now())).toEqual([]);
  });
});
