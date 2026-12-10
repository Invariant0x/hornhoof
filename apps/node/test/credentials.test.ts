import { constants as bufferLimits } from 'node:buffer';
import { existsSync, linkSync, mkdirSync, mkdtempSync, opendirSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, truncateSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { WebSocketServer, type WebSocket } from 'ws';
import { applyCredential, credentialSecrets, dropCredential, heldCredential, keepRefusedSignIn, ownSignIn, refusedSignIn } from '../src/credentials.js';
import { nodeIdentity, seal, unseal } from '../src/keys.js';
import { runNode } from '../src/main.js';
import { kimiModels } from '../src/providers/kimi.js';
import type { ProviderAdapter } from '../src/runner.js';
import { writeState } from '../src/state.js';
import { planToken } from '../src/providers/claude-terminal.js';
import { readAccount } from '../src/account.js';
import { claudeAdapter } from '../src/providers/claude.js';
import { eventually } from '../../../test-support/eventually.mjs';
import { testPort } from '../../../test-support/ports.mjs';

vi.mock('node:fs', async original => {
  const fs = await original<typeof import('node:fs')>();
  return { ...fs, readdirSync: vi.fn(fs.readdirSync), opendirSync: vi.fn(fs.opendirSync) };
});

const TOKEN = 'sk-ant-oat01-' + 'a'.repeat(40);
const bytes = (s: string) => new TextEncoder().encode(s);

const adapter: ProviderAdapter = {
  install: async () => {},
  loggedIn: async () => true,
  login: async () => {},
  secrets: async () => [],
  run: async () => ({ ok: true, sessionId: null, result: '', output: '', error: null, limits: null }),
};

async function fakeServer() {
  const server = new WebSocketServer({ port: await testPort(), host: '127.0.0.1' });
  onTestFinished(() => server.close());
  await new Promise(r => server.once('listening', r));
  const received: { type: string; [k: string]: unknown }[] = [];
  let socket: WebSocket | null = null;
  server.on('connection', s => {
    socket = s;
    s.on('message', data => received.push(JSON.parse(String(data))));
  });
  const wait = (check: () => boolean) => eventually(check);
  const send = (m: object) => socket!.send(JSON.stringify(m));
  /* A node with no sign-in to start answers at once, after everything it sent before. */
  const marked = async () => {
    const answers = received.filter(m => m.type === 'login.done').length;
    send({ type: 'login.start', fresh: false });
    await wait(() => received.filter(m => m.type === 'login.done').length > answers);
  };
  return { url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, received, send, wait, marked };
}

/* The node's own timers that look again, on a clock the test moves. */
const fakeLooks = () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  onTestFinished(() => { vi.useRealTimers(); });
};

async function node(more: Partial<Parameters<typeof runNode>[0]> = {}, dir = mkdtempSync(join(tmpdir(), 'hh-cred-'))) {
  const server = await fakeServer();
  writeState(dir, { server: server.url, subscriptionId: 's1', provider: 'claude', key: 'node-key-1234567890' });
  const lines: string[] = [];
  const running = await runNode({ dir, adapter, log: l => void lines.push(l), ...more });
  onTestFinished(() => running.stop());
  await server.wait(() => server.received.some(m => m.type === 'hello'));
  const me = await nodeIdentity(dir);
  return { server, dir, home: join(dir, 'home'), me, lines };
}

describe('a sign-in Hornhoof hands a node', () => {
  it('is opened with its key and kept where Claude Code reads it, readable by the node alone', async () => {
    const { server, home, me } = await node();
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    const file = join(home, 'claude-oauth-token');
    await server.wait(() => existsSync(file));
    expect(readFileSync(file, 'utf8').trim()).toBe(TOKEN);
    expect(statSync(file).mode & 0o777).toBe(0o600);
    /* The node says it is signed in now. */
    await server.wait(() => server.received.some(m => m.type === 'status' && m.loggedIn === true));
  });

  it('sealed to another node changes nothing, and the node says so without the value', async () => {
    const { server, home, lines } = await node();
    const other = await nodeIdentity(mkdtempSync(join(tmpdir(), 'hh-other-')));
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [other.recipient]) });
    await server.wait(() => lines.some(l => l.includes('not for this node')));
    expect(existsSync(join(home, 'claude-oauth-token'))).toBe(false);
    expect(lines.join('\n')).not.toContain(TOKEN);
  });

  it('is sealed again for the nodes Hornhoof names, each of which opens only its own', async () => {
    const { server, me } = await node();
    server.send({ type: 'cred.put', kind: 'claude_token', version: 3, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    await server.wait(() => server.received.some(m => m.type === 'status'));
    const [one, two, three] = await Promise.all([1, 2, 3].map(() => nodeIdentity(mkdtempSync(join(tmpdir(), 'hh-peer-')))));
    server.send({ type: 'cred.seal', kind: 'claude_token', version: 3, recipients: [{ nodeId: 'node-1', publicKey: one!.recipient }, { nodeId: 'node-2', publicKey: two!.recipient }] });
    await server.wait(() => server.received.some(m => m.type === 'cred.sealed'));
    const sealed = server.received.find(m => m.type === 'cred.sealed') as unknown as { kind: string; version: number; envelopes: { nodeId: string; sealed: string }[] };
    expect(sealed).toMatchObject({ kind: 'claude_token', version: 3 });
    expect(sealed.envelopes.map(e => e.nodeId)).toEqual(['node-1', 'node-2']);
    expect(new TextDecoder().decode(await unseal(sealed.envelopes[0]!.sealed, one!.identity))).toBe(TOKEN);
    expect(new TextDecoder().decode(await unseal(sealed.envelopes[1]!.sealed, two!.identity))).toBe(TOKEN);
    await expect(unseal(sealed.envelopes[0]!.sealed, three!.identity)).rejects.toThrow();
    await expect(unseal(sealed.envelopes[1]!.sealed, one!.identity)).rejects.toThrow();
  });
});

describe('applying a sign-in', () => {
  const dirs = () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-apply-'));
    return { dir, home: join(dir, 'home') };
  };

  it("writes a Kimi key as a provider of Kimi Code's settings and keeps what was there", () => {
    const { dir, home } = dirs();
    mkdirSync(home, { recursive: true });
    const before = [
      'default_model = "kimi-code/k3"',
      'show_thinking = true',
      '',
      '[models."kimi-code/k3"]',
      'provider = "managed:kimi-code"',
      'model = "k3"',
      'max_context_size = 262144',
      'display_name = "K3"',
      '',
      '[models."kimi-code/kimi-for-coding".overrides]',
      'max_output_size = 32000',
      '',
    ].join('\n');
    writeFileSync(join(home, 'config.toml'), before);
    applyCredential(dir, home, 'kimi_key', bytes('sk-kimi-0123456789abcdef\n'));
    const after = readFileSync(join(home, 'config.toml'), 'utf8');
    expect(after).toContain('[providers."hornhoof-key"]\ntype = "kimi"\nbase_url = "https://api.kimi.com/coding/v1"\napi_key = "sk-kimi-0123456789abcdef"\n');
    expect(after).toContain('[models."kimi-code/kimi-for-coding"]\nprovider = "hornhoof-key"\nmodel = "kimi-for-coding"\n');
    expect(after).toMatch(/^default_model = "kimi-code\/kimi-for-coding"\n/);
    expect(after).toContain('show_thinking = true');
    expect(after).toContain('[models."kimi-code/kimi-for-coding".overrides]\nmax_output_size = 32000');
    expect(after.match(/default_model/g)).toHaveLength(1);
    expect(kimiModels(after).map(m => m.id).sort()).toEqual(['kimi-code/k3', 'kimi-code/kimi-for-coding']);
    /* A second key replaces the first instead of adding another provider. */
    applyCredential(dir, home, 'kimi_key', bytes('sk-kimi-fedcba9876543210'));
    const again = readFileSync(join(home, 'config.toml'), 'utf8');
    expect(again.match(/\[providers\."hornhoof-key"\]/g)).toHaveLength(1);
    expect(again).not.toContain('sk-kimi-0123456789abcdef');
    expect(heldCredential(home, 'kimi_key')).toEqual(bytes('sk-kimi-fedcba9876543210'));
    expect(credentialSecrets(home)).toEqual(['sk-kimi-fedcba9876543210']);
    dropCredential(home, 'kimi_key');
    expect(readFileSync(join(home, 'config.toml'), 'utf8')).not.toContain('hornhoof-key');
    expect(heldCredential(home, 'kimi_key')).toBeNull();
  });

  it('refuses a key that is not one plain word, which could break the settings it goes into', () => {
    const { dir, home } = dirs();
    expect(() => applyCredential(dir, home, 'kimi_key', bytes('sk-kimi"\n[providers.evil]'))).toThrow();
    expect(() => applyCredential(dir, home, 'claude_token', bytes('two words'))).toThrow();
    expect(existsSync(join(home, 'config.toml'))).toBe(false);
  });

  it("writes a Codex sign-in only while the node holds the plan's lease", () => {
    const { dir, home } = dirs();
    const auth = JSON.stringify({ tokens: { access_token: 'codex-access-0123456789abcdef', refresh_token: 'codex-refresh-0123456789abcdef' } });
    expect(applyCredential(dir, home, 'codex_auth', bytes(auth))).toBe(false);
    expect(existsSync(join(home, 'auth.json'))).toBe(false);
    writeFileSync(join(dir, 'codex-lease'), '');
    expect(applyCredential(dir, home, 'codex_auth', bytes(auth))).toBe(true);
    expect(JSON.parse(readFileSync(join(home, 'auth.json'), 'utf8'))).toEqual(JSON.parse(auth));
    expect(() => applyCredential(dir, home, 'codex_auth', bytes('not json'))).toThrow();
  });

  it('writes a GLM key where Claude Code in GLM mode reads it', () => {
    const { dir, home } = dirs();
    applyCredential(dir, home, 'glm_key', bytes('glm-key-0123456789abcdef'));
    expect(readFileSync(join(home, 'glm-key'), 'utf8').trim()).toBe('glm-key-0123456789abcdef');
    expect(credentialSecrets(home)).toEqual(['glm-key-0123456789abcdef']);
  });
});

describe('a sign-in its program refused', () => {
  it('keeps the node signed out until the sign-in changes, so turns do not go round on it', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const refusing: ProviderAdapter = { ...adapter, run: async () => ({ ok: false, sessionId: null, result: '', output: 'Not logged in', error: 'not_logged_in', limits: null }) };
    fakeLooks();
    const { server, me } = await node({ adapter: refusing, loginCheckMs: 30 }, dir);
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    await server.wait(() => existsSync(join(dir, 'home', 'claude-oauth-token')));
    server.send({ type: 'job.run', jobId: 'j1', provider: 'claude', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null });
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === false);
    /* Three looks again find the same sign-in, and what they would say comes before the mark. */
    await vi.advanceTimersByTimeAsync(90);
    await server.marked();
    expect(server.received.filter(m => m.type === 'status').at(-1)).toMatchObject({ loggedIn: false });
    /* A new sign-in from Hornhoof is tried again. */
    server.send({ type: 'cred.put', kind: 'claude_token', version: 2, sealed: await seal(bytes(TOKEN.replace('a', 'b')), [me.recipient]) });
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === true);
  });

  /* A provider that refuses every sign-in for a while must not get a new turn in a terminal every look. */
  it.each([
    ['ended on the sign-in', { error: 'not_logged_in' as const }],
    ['failed on the sign-in', { error: 'agent_failed' as const, failure: { kind: 'auth' as const, text: 'authentication_failed: Please run /login', retryable: false } }],
  ])('keeps the node signed out after a turn that %s, with no sign-in from Hornhoof to compare, until one comes', async (_, ended) => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const refusing: ProviderAdapter = { ...adapter, run: async () => ({ ok: false, sessionId: null, result: '', output: '', limits: null, ...ended }) };
    fakeLooks();
    const { server, me } = await node({ adapter: refusing, loginCheckMs: 30 }, dir);
    server.send({ type: 'job.run', jobId: 'j1', provider: 'claude', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null });
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === false);
    await vi.advanceTimersByTimeAsync(90);
    await server.marked();
    expect(server.received.filter(m => m.type === 'status').at(-1)).toMatchObject({ loggedIn: false });
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === true);
  });

  it('recovers automatically on periodic recheck, login.check, or a succeeding live turn after a transient provider auth error', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    let healthy = false;
    const transient: ProviderAdapter = {
      ...adapter,
      run: async () =>
        healthy
          ? { ok: true, sessionId: 's-live', result: 'Done.', output: 'Done.', error: null, limits: null }
          : { ok: false, sessionId: null, result: '', output: '', limits: null, error: 'agent_failed', failure: { kind: 'auth', text: 'oauth_org_not_allowed', retryable: false } },
      oneCall: async () =>
        healthy
          ? { ok: true, sessionId: null, result: 'OK', output: 'OK', error: null, limits: null }
          : { ok: false, sessionId: null, result: '', output: 'oauth_org_not_allowed', error: 'not_logged_in', limits: null },
    };
    fakeLooks();
    const { server, me } = await node({ adapter: transient, loginCheckMs: 30 }, dir);
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    await server.wait(() => existsSync(join(dir, 'home', 'claude-oauth-token')));

    const job = (jobId: string) => ({ type: 'job.run', jobId, provider: 'claude', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null });
    server.send(job('j-blip-1'));
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === false);

    /* While the provider still refuses the token, login.check reports signed out and keeps loggedIn false. */
    server.send({ type: 'login.check' });
    await server.wait(() => server.received.some(m => m.type === 'login.step' && m.step === 'failed'));
    expect(server.received.filter(m => m.type === 'status').at(-1)).toMatchObject({ loggedIn: false });

    /* Provider recovers: periodic background recheck clears refused and marks the node signed in again. */
    healthy = true;
    await vi.advanceTimersByTimeAsync(180);
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === true);

    /* A second blip also clears immediately when a running turn on the node finishes ok. */
    healthy = false;
    server.send(job('j-blip-2'));
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === false);
    healthy = true;
    server.send(job('j-live-ok'));
    await server.wait(() => server.received.some(m => m.type === 'job.done' && m.jobId === 'j-live-ok' && m.ok === true));
    expect(server.received.filter(m => m.type === 'status').at(-1)).toMatchObject({ loggedIn: true });
  });
});

describe('a sign-in its program refused, when the node starts again (#2424)', () => {
  const lastStatus = (received: { type: string; [k: string]: unknown }[]) => received.filter(m => m.type === 'status').at(-1);
  const statuses = (received: { type: string }[]) => received.filter(m => m.type === 'status').length;
  const revoked: ProviderAdapter = { ...adapter, run: async () => ({ ok: false, sessionId: null, result: '', output: 'OAuth token revoked', error: 'not_logged_in', limits: null }) };
  const job = { type: 'job.run', jobId: 'j1', provider: 'claude', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null };

  it('stays signed out with the same sign-in, so it gets no turn, and is ready at once on a new sign-in from Hornhoof', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    fakeLooks();
    /* The node before the update: the provider revoked the plan's sign-in, and its program said so on a turn. */
    const before = await fakeServer();
    writeState(dir, { server: before.url, subscriptionId: 's1', provider: 'claude', key: 'node-key-1234567890' });
    const first = await runNode({ dir, adapter: revoked, log: () => {}, loginCheckMs: 30 });
    let firstStopped = false;
    onTestFinished(() => { if (!firstStopped) first.stop(); });
    await before.wait(() => before.received.some(m => m.type === 'hello'));
    const me = await nodeIdentity(dir);
    const put = async (to: { send: (m: object) => void }, version: number, token: string) =>
      to.send({ type: 'cred.put', kind: 'claude_token', version, sealed: await seal(bytes(token), [me.recipient]) });
    await put(before, 1, TOKEN);
    await before.wait(() => existsSync(join(dir, 'home', 'claude-oauth-token')));
    before.send(job);
    await before.wait(() => lastStatus(before.received)?.loggedIn === false);
    first.stop();
    firstStopped = true;

    /* It starts again on its volume with the same sign-in in its home, which its program takes for a good one, and Hornhoof
       hands it that sign-in again. */
    const { server } = await node({ loginCheckMs: 30 }, dir);
    expect(server.received.find(m => m.type === 'hello')).toMatchObject({ loggedIn: false });
    /* The same bytes under a new version are the same revoked sign-in. Each put is answered with a status before the next. */
    for (const version of [1, 2]) {
      const said = statuses(server.received);
      await put(server, version, TOKEN);
      await server.wait(() => statuses(server.received) > said);
    }
    await vi.advanceTimersByTimeAsync(90);
    await server.marked();
    expect(server.received.filter(m => (m.type === 'status' || m.type === 'hello') && m.loggedIn === true)).toEqual([]);
    /* A new sign-in, as its owner gives once in Hornhoof, is tried at once. */
    await put(server, 3, TOKEN.replace('a', 'b'));
    await server.wait(() => lastStatus(server.received)?.loggedIn === true);
    expect(refusedSignIn(dir)).toBeNull();
  });

  it('keeps a plan signed in on the machine itself signed out after a restart, and is ready at once when it signs in there again', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const home = join(dir, 'home');
    mkdirSync(home, { recursive: true });
    /* Claude Code signed in in a terminal keeps its sign-in in its own file; Hornhoof gave the node none. */
    const signInHere = (letter: string) =>
      writeFileSync(join(home, '.credentials.json'), JSON.stringify({ claudeAiOauth: { accessToken: `sk-ant-oat01-${letter.repeat(40)}`, refreshToken: `sk-ant-ort01-${letter.repeat(40)}` } }));
    signInHere('c');
    fakeLooks();
    const before = await fakeServer();
    writeState(dir, { server: before.url, subscriptionId: 's1', provider: 'claude', key: 'node-key-1234567890' });
    const first = await runNode({ dir, adapter: revoked, log: () => {}, loginCheckMs: 30 });
    let firstStopped = false;
    onTestFinished(() => { if (!firstStopped) first.stop(); });
    await before.wait(() => before.received.some(m => m.type === 'hello'));
    before.send(job);
    await before.wait(() => lastStatus(before.received)?.loggedIn === false);
    first.stop();
    firstStopped = true;

    const { server } = await node({ loginCheckMs: 30 }, dir);
    expect(server.received.find(m => m.type === 'hello')).toMatchObject({ loggedIn: false });
    /* Its owner signs in again in a terminal on the machine, and the next look finds it. */
    signInHere('d');
    await vi.advanceTimersByTimeAsync(90);
    await server.wait(() => lastStatus(server.received)?.loggedIn === true);
    expect(refusedSignIn(dir)).toBeNull();
  });

  it('takes no new sign-in that came while a turn ran for refused when that turn fails on the old one', async () => {
    let release!: () => void;
    const held = new Promise<void>(resolve => { release = resolve; });
    const failsLate: ProviderAdapter = { ...adapter, run: async input => { await held; return revoked.run(input); } };
    const { server, dir, me } = await node({ adapter: failsLate });
    const put = async (version: number, token: string) =>
      server.send({ type: 'cred.put', kind: 'claude_token', version, sealed: await seal(bytes(token), [me.recipient]) });
    await put(1, TOKEN);
    await server.wait(() => statuses(server.received) > 0 && lastStatus(server.received)?.loggedIn === true);
    server.send(job);
    await server.wait(() => server.received.some(m => m.type === 'job.started'));
    /* Its owner signs in again in Hornhoof while the turn still runs on the old sign-in. */
    const said = statuses(server.received);
    await put(2, TOKEN.replace('a', 'b'));
    await server.wait(() => statuses(server.received) > said);
    release();
    await server.wait(() => server.received.some(m => m.type === 'job.done'));
    const ended = server.received.findIndex(m => m.type === 'job.done');
    await server.wait(() => server.received.slice(ended).some(m => m.type === 'status'));
    expect(server.received.slice(ended).find(m => m.type === 'status')).toMatchObject({ loggedIn: true });
    expect(refusedSignIn(dir)).toBeNull();
  });

  it('still tells Hornhoof it is signed out when the mark cannot be kept for a restart', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    /* Something the node cannot replace stands where the mark goes. */
    mkdirSync(join(dir, 'signin-refused'));
    const { server, me, lines } = await node({ adapter: revoked }, dir);
    server.send({ type: 'cred.put', kind: 'claude_token', version: 1, sealed: await seal(bytes(TOKEN), [me.recipient]) });
    await server.wait(() => lastStatus(server.received)?.loggedIn === true);
    server.send(job);
    await server.wait(() => lastStatus(server.received)?.loggedIn === false || lines.some(l => l.includes('A message from Hornhoof failed')));
    expect(lastStatus(server.received)).toMatchObject({ loggedIn: false });
    expect(lines.filter(l => l.includes('could not be kept for a restart'))).toHaveLength(1);
  });

  it("reads a sign-in a program made on the machine from its own files, so another one there tells from it", () => {
    const home = mkdtempSync(join(tmpdir(), 'hh-own-'));
    const text = (kind: Parameters<typeof ownSignIn>[1]) => {
      const held = ownSignIn(home, kind);
      return held === null ? null : new TextDecoder().decode(held);
    };
    expect(text('claude_token')).toBeNull();
    expect(text('kimi_key')).toBeNull();
    writeFileSync(join(home, '.credentials.json'), '{"claudeAiOauth":{"accessToken":"one"}}');
    expect(text('claude_token')).toContain('"one"');
    /* Kimi Code keeps one file for each of its sign-ins, in its credentials folder, read in the order of their names. */
    mkdirSync(join(home, 'credentials'));
    writeFileSync(join(home, 'credentials', 'kimi-code.json'), '{"access_token":"two"}');
    writeFileSync(join(home, 'credentials', 'a-first.json'), '{"access_token":"three"}');
    const kimi = text('kimi_key')!;
    expect(kimi.indexOf('three')).toBeLessThan(kimi.indexOf('two'));
    writeFileSync(join(home, 'credentials', 'kimi-code.json'), '{"access_token":"four"}');
    expect(text('kimi_key')).not.toBe(kimi);
    /* Codex and GLM keep theirs in the file Hornhoof writes, which the node reads already. */
    expect(text('codex_auth')).toBeNull();
    expect(text('glm_key')).toBeNull();
  });

  it('keeps only the SHA-256 of the sign-in, readable by the node alone, and takes nothing else for a mark', () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const file = join(dir, 'signin-refused');
    expect(refusedSignIn(dir)).toBeNull();
    keepRefusedSignIn(dir, 'f'.repeat(64));
    expect(refusedSignIn(dir)).toBe('f'.repeat(64));
    expect(readFileSync(file, 'utf8')).toBe(`${'f'.repeat(64)}\n`);
    expect(statSync(file).mode & 0o777).toBe(0o600);
    /* With no sign-in to name nothing is kept, and an empty or cut file, as a crash leaves, is no mark. */
    keepRefusedSignIn(dir, '');
    expect(existsSync(file)).toBe(false);
    for (const text of ['', '\n', 'f'.repeat(63), 'not a hash\n', TOKEN, 'F'.repeat(64)]) {
      writeFileSync(file, text);
      expect(refusedSignIn(dir)).toBeNull();
    }
    keepRefusedSignIn(dir, null);
    expect(existsSync(file)).toBe(false);
  });
});

/* #2473: the agents own the plan's home, and the node reads a sign-in its program made there, as in a terminal, for its
   digest. A file of it as long as a string may be, which takes no disk, hung each turn of the plan on its node, and with the
   mark of a refused sign-in kept it threw as the node started and as it looked again. Only small files of it are read. */
describe("a program's own sign-in, in which the agents can put anything (#2473)", () => {
  const job = { type: 'job.run', jobId: 'j1', provider: 'claude', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null };
  /* A node whose plan's program keeps its own sign-in in a file nearly as long as a string may be: read whole, its name
     before it makes too long a string. */
  const hugeSignIn = () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-own-huge-'));
    onTestFinished(() => { rmSync(dir, { recursive: true, force: true }); });
    const file = join(dir, 'home', '.credentials.json');
    mkdirSync(join(dir, 'home'), { recursive: true });
    writeFileSync(file, '');
    truncateSync(file, bufferLimits.MAX_STRING_LENGTH - 8);
    return dir;
  };

  it('ends every turn of the plan on its node though the file of its own sign-in is huge', async () => {
    const { server } = await node({}, hugeSignIn());
    server.send(job);
    await server.wait(() => server.received.some(m => m.type === 'job.done'));
    expect(server.received.find(m => m.type === 'job.done')).toMatchObject({ jobId: 'j1', ok: true });
  });

  it('starts, and looks again on its timer, with a refused sign-in marked though the file of its own sign-in is huge', async () => {
    const dir = hugeSignIn();
    keepRefusedSignIn(dir, 'f'.repeat(64));
    fakeLooks();
    const { server, lines } = await node({ loginCheckMs: 30 }, dir);
    await vi.advanceTimersByTimeAsync(90);
    await server.marked();
    expect(server.received.filter(m => m.type === 'hello')).toHaveLength(1);
    expect(lines.filter(line => line.includes('Invalid string length'))).toEqual([]);
  });

  it('reads no file of it larger than a sign-in is, no folder of it that is a link, and no folder of more files than a sign-in has', () => {
    const home = mkdtempSync(join(tmpdir(), 'hh-own-'));
    const elsewhere = mkdtempSync(join(tmpdir(), 'hh-own-elsewhere-'));
    onTestFinished(() => { for (const made of [home, elsewhere]) rmSync(made, { recursive: true, force: true }); });
    writeFileSync(join(home, '.credentials.json'), 'x'.repeat(64 * 1024 + 1));
    expect(ownSignIn(home, 'claude_token')).toBeNull();
    writeFileSync(join(home, '.credentials.json'), 'x'.repeat(64 * 1024));
    expect(ownSignIn(home, 'claude_token')).not.toBeNull();
    writeFileSync(join(elsewhere, 'kimi-code.json'), '{"access_token":"two"}');
    symlinkSync(elsewhere, join(home, 'credentials'));
    expect(ownSignIn(home, 'kimi_key')).toBeNull();
    rmSync(join(home, 'credentials'));
    mkdirSync(join(home, 'credentials'));
    for (let n = 0; n < 17; n++) writeFileSync(join(home, 'credentials', `s${n}.json`), '{}');
    expect(ownSignIn(home, 'kimi_key')).toBeNull();
    rmSync(join(home, 'credentials', 's16.json'));
    expect(ownSignIn(home, 'kimi_key')).not.toBeNull();
  });

  /* Security #2473: the agents may put millions of names in the folder, and the node reads it at each turn's start: it reads
     no more of its names than one past what a sign-in has, never the folder whole. */
  it('reads no more names of a folder of it than one past what a sign-in has, however many it holds', () => {
    const home = mkdtempSync(join(tmpdir(), 'hh-own-wide-'));
    onTestFinished(() => { rmSync(home, { recursive: true, force: true }); });
    const folder = join(home, 'credentials');
    mkdirSync(folder);
    for (let n = 0; n < 500; n++) writeFileSync(join(folder, `s${n}.json`), '{}');
    const actual = vi.mocked(opendirSync).getMockImplementation()!;
    let read = 0;
    vi.mocked(opendirSync).mockImplementation((path, options) => {
      const dir = actual(path, options);
      if (String(path) !== folder) return dir;
      const readSync = dir.readSync.bind(dir);
      return Object.assign(dir, { readSync: () => { read++; return readSync(); } });
    });
    onTestFinished(() => { vi.mocked(opendirSync).mockImplementation(actual); });
    vi.mocked(readdirSync).mockClear();

    expect(ownSignIn(home, 'kimi_key')).toBeNull();
    expect(vi.mocked(readdirSync).mock.calls.filter(([path]) => String(path) === folder)).toEqual([]);
    expect(read).toBeGreaterThan(0);
    expect(read).toBeLessThanOrEqual(17);
  });

  /* #2473 review: the sign-in Hornhoof gave lies in the same home and is read before the program's own, at each turn's start. */
  it('reads no file of the sign-in Hornhoof gave larger than a sign-in is', () => {
    const home = mkdtempSync(join(tmpdir(), 'hh-held-'));
    onTestFinished(() => { rmSync(home, { recursive: true, force: true }); });
    writeFileSync(join(home, 'claude-oauth-token'), 'x'.repeat(64 * 1024 + 1));
    writeFileSync(join(home, 'auth.json'), 'x'.repeat(64 * 1024 + 1));
    expect(heldCredential(home, 'claude_token')).toBeNull();
    expect(heldCredential(home, 'codex_auth')).toBeNull();
    expect(credentialSecrets(home)).toEqual([]);
    writeFileSync(join(home, 'claude-oauth-token'), `${TOKEN}\n`);
    expect(new TextDecoder().decode(heldCredential(home, 'claude_token')!)).toBe(TOKEN);
    expect(credentialSecrets(home)).toEqual([TOKEN]);
  });
});

describe("sign-in files in the agents' home", () => {
  /* Agents own the plan's home and can put a link there to a file only the node reads, such as its key. */
  const swapped = (make: (target: string, path: string) => void) => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-swap-'));
    const home = join(dir, 'home');
    mkdirSync(home);
    const key = join(dir, 'node-key');
    writeFileSync(key, `AGE-SECRET-KEY-1${'Q'.repeat(40)}\n`);
    for (const f of ['claude-oauth-token', 'auth.json', 'kimi-key', 'glm-key', 'config.toml']) make(key, join(home, f));
    return { dir, home };
  };

  for (const [what, make] of [['a link', symlinkSync], ['a second name', linkSync]] as const) {
    it(`are not read through ${what} an agent put there, so no file of the node reaches the agents`, async () => {
      const { dir, home } = swapped(make);
      expect(planToken(home)).toBeNull();
      expect(heldCredential(home, 'claude_token')).toBeNull();
      expect(heldCredential(home, 'codex_auth')).toBeNull();
      expect(credentialSecrets(home)).toEqual([]);
      expect(await readAccount('codex', home, {})).toBeNull();
      /* A GLM plan's program does not get the file in its env either. */
      expect(await claudeAdapter({ home, tools: dir, mode: 'glm' }).loggedIn()).toBe(false);
      /* A Kimi key keeps the settings it finds; a swapped settings file is not one. */
      applyCredential(dir, home, 'kimi_key', bytes('sk-kimi-0123456789abcdef'));
      expect(readFileSync(join(home, 'config.toml'), 'utf8')).not.toContain('AGE-SECRET-KEY');
    });
  }
});

describe("a Codex plan's lease on a node", () => {
  const auth = (n: number) => JSON.stringify({ tokens: { access_token: `codex-access-${n}-0123456789abcdef`, refresh_token: `codex-refresh-${n}-0123456789abcdef` } });
  const holder = (dir: string) => {
    mkdirSync(join(dir, 'home'), { recursive: true });
    writeFileSync(join(dir, 'home', 'auth.json'), auth(1));
    writeFileSync(join(dir, 'codex-lease'), '');
  };
  const JOB = { type: 'job.run', provider: 'codex', secret: null, subscriptionId: 's1', sessionId: null, model: null, timeoutMs: 2_147_483_647 - 30_000, prompt: 'hi', instructions: null, toolToken: null };
  const sealedCount = (received: { type: string }[]) => received.filter(m => m.type === 'cred.sealed').length;

  it('seals a sign-in Codex renewed in a turn once for the plan, and nothing when it stayed the same', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    holder(dir);
    let next: string | null = null;
    const renewing: ProviderAdapter = {
      ...adapter,
      run: async () => {
        if (next) writeFileSync(join(dir, 'home', 'auth.json'), next);
        return { ok: true, sessionId: null, result: '', output: '', error: null, limits: null };
      },
    };
    const { server, me } = await node({ adapter: renewing }, dir);
    const peer = await nodeIdentity(mkdtempSync(join(tmpdir(), 'hh-peer-')));
    server.send({ type: 'cred.seal', kind: 'codex_auth', version: 4, recipients: [{ nodeId: 'n-self', publicKey: me.recipient }, { nodeId: 'n-peer', publicKey: peer.recipient }] });
    await server.wait(() => sealedCount(server.received) === 1);
    next = auth(2);
    server.send({ ...JOB, jobId: 'j1' });
    await server.wait(() => sealedCount(server.received) === 2);
    const renewed = server.received.filter((m): m is { type: string; kind: string; version: number; envelopes: { nodeId: string; sealed: string }[] } => m.type === 'cred.sealed')[1];
    expect(renewed).toMatchObject({ kind: 'codex_auth', version: 5 });
    expect(new TextDecoder().decode(await unseal(renewed.envelopes.find(e => e.nodeId === 'n-peer')!.sealed, peer.identity))).toBe(auth(2));
    next = null;
    server.send({ ...JOB, jobId: 'j2' });
    await server.wait(() => server.received.some(m => m.type === 'job.done' && m.jobId === 'j2'));
    /* Each sealing takes the next number at once, so the next renewal shows whether the turn that changed nothing sealed. */
    next = auth(3);
    server.send({ ...JOB, jobId: 'j3' });
    await server.wait(() => sealedCount(server.received) === 3);
    const third = server.received.filter((m): m is { type: string; version: number; envelopes: { nodeId: string; sealed: string }[] } => m.type === 'cred.sealed')[2]!;
    expect(third.version).toBe(6);
    expect(new TextDecoder().decode(await unseal(third.envelopes.find(e => e.nodeId === 'n-peer')!.sealed, peer.identity))).toBe(auth(3));
  });

  it('seals a renewed sign-in for a node that joined under the same number too, and takes no list under an older one', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    holder(dir);
    const { server, me } = await node({ leaseCheckMs: 50 }, dir);
    const peer = await nodeIdentity(mkdtempSync(join(tmpdir(), 'hh-peer-')));
    const askToSeal = (version: number, nodeId: string, publicKey: string) => server.send({ type: 'cred.seal', kind: 'codex_auth', version, recipients: [{ nodeId, publicKey }] });
    server.send({ type: 'cred.seal', kind: 'codex_auth', version: 4, recipients: [{ nodeId: 'n-self', publicKey: me.recipient }, { nodeId: 'n-peer', publicKey: peer.recipient }] });
    await server.wait(() => sealedCount(server.received) === 1);
    askToSeal(4, 'n-late', peer.recipient);
    await server.wait(() => sealedCount(server.received) === 2);
    askToSeal(4, 'n-peer', peer.recipient);
    await server.wait(() => sealedCount(server.received) === 3);
    askToSeal(3, 'n-old', peer.recipient);
    await server.wait(() => sealedCount(server.received) === 4);
    writeFileSync(join(dir, 'home', 'auth.json'), auth(2));
    await server.wait(() => sealedCount(server.received) === 5);
    const renewed = server.received.filter((m): m is { type: string; version: number; envelopes: { nodeId: string }[] } & { [k: string]: unknown } => m.type === 'cred.sealed')[4]!;
    expect(renewed.version).toBe(5);
    expect(renewed.envelopes.map(e => e.nodeId).sort()).toEqual(['n-late', 'n-peer', 'n-self']);
  });

  it('holds no sign-in of a plan on the built-in node, whatever it is told', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const server = await fakeServer();
    const running = await runNode({ dir, adapter, log: () => {}, builtin: { server: server.url, key: 'node-key-1234567890' } });
    onTestFinished(() => running.stop());
    await server.wait(() => server.received.some(m => m.type === 'hello'));
    const me = await nodeIdentity(dir);
    server.send({ type: 'cred.lease', hold: true });
    server.send({ type: 'cred.put', kind: 'codex_auth', version: 1, sealed: await seal(bytes(auth(1)), [me.recipient]) });
    /* Both went in turn before the mark, and the built-in node turns each down at once. */
    await server.marked();
    expect(existsSync(join(dir, 'codex-lease'))).toBe(false);
    expect(existsSync(join(dir, 'home', 'auth.json'))).toBe(false);
  });

  it('seals a sign-in Codex renewed between turns when it looks again', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    holder(dir);
    fakeLooks();
    const { server, me } = await node({ leaseCheckMs: 50 }, dir);
    server.send({ type: 'cred.seal', kind: 'codex_auth', version: 1, recipients: [{ nodeId: 'n-self', publicKey: me.recipient }] });
    await server.wait(() => sealedCount(server.received) === 1);
    writeFileSync(join(dir, 'home', 'auth.json'), auth(3));
    await vi.advanceTimersByTimeAsync(50);
    await server.wait(() => sealedCount(server.received) === 2);
    /* Three more looks find it the same. Each sealing takes the next number at once, so the next renewal shows whether
       they sealed. */
    await vi.advanceTimersByTimeAsync(150);
    writeFileSync(join(dir, 'home', 'auth.json'), auth(4));
    await vi.advanceTimersByTimeAsync(50);
    await server.wait(() => sealedCount(server.received) === 3);
    const sealed = server.received.filter((m): m is { type: string; version: number; envelopes: { nodeId: string; sealed: string }[] } => m.type === 'cred.sealed');
    expect(sealed.map(m => m.version)).toEqual([1, 2, 3]);
    expect(new TextDecoder().decode(await unseal(sealed[2]!.envelopes[0]!.sealed, me.identity))).toBe(auth(4));
  });

  it('takes the plan over from the messages of a move sent all at once, and seals what it got and what Codex renews', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    const { server, me } = await node({ leaseCheckMs: 50 }, dir);
    const peer = await nodeIdentity(mkdtempSync(join(tmpdir(), 'hh-peer-')));
    const recipients = [{ nodeId: 'n-self', publicKey: me.recipient }, { nodeId: 'n-peer', publicKey: peer.recipient }];
    server.send({ type: 'cred.lease', hold: true });
    server.send({ type: 'cred.put', kind: 'codex_auth', version: 2, sealed: await seal(bytes(auth(5)), [me.recipient]) });
    server.send({ type: 'cred.seal', kind: 'codex_auth', version: 2, recipients });
    await server.wait(() => sealedCount(server.received) === 1);
    const first = server.received.find(m => m.type === 'cred.sealed') as unknown as { version: number; envelopes: { nodeId: string; sealed: string }[] };
    expect(first.version).toBe(2);
    expect(new TextDecoder().decode(await unseal(first.envelopes.find(e => e.nodeId === 'n-peer')!.sealed, peer.identity))).toBe(auth(5));
    writeFileSync(join(dir, 'home', 'auth.json'), auth(6));
    await server.wait(() => sealedCount(server.received) === 2);
    expect(server.received.filter(m => m.type === 'cred.sealed')[1]).toMatchObject({ version: 3 });
  });

  it('as a spare machine stays signed out though a Codex still running there writes its file back', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    holder(dir);
    fakeLooks();
    const { server, me } = await node({ adapter: { ...adapter, loggedIn: async () => existsSync(join(dir, 'home', 'auth.json')) }, loginCheckMs: 30 }, dir);
    server.send({ type: 'cred.lease', hold: false });
    await server.wait(() => server.received.some(m => m.type === 'status' && m.loggedIn === false));
    expect(existsSync(join(dir, 'codex-spare'))).toBe(true);
    writeFileSync(join(dir, 'home', 'auth.json'), auth(9));
    /* Three looks again find it spare, and what they would say comes before the mark. */
    await vi.advanceTimersByTimeAsync(90);
    await server.marked();
    expect(server.received.filter(m => m.type === 'status').at(-1)).toMatchObject({ loggedIn: false });
    /* Given the plan, it works again. */
    server.send({ type: 'cred.lease', hold: true });
    server.send({ type: 'cred.put', kind: 'codex_auth', version: 3, sealed: await seal(bytes(auth(10)), [me.recipient]) });
    await server.wait(() => server.received.filter(m => m.type === 'status').at(-1)?.loggedIn === true);
    expect(existsSync(join(dir, 'codex-spare'))).toBe(false);
  });

  it('given up, takes the sign-in away and says the node is signed out; held again, keeps the one it gets', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-cred-'));
    holder(dir);
    const signedIn: ProviderAdapter = { ...adapter, loggedIn: async () => existsSync(join(dir, 'home', 'auth.json')) };
    const { server, me } = await node({ adapter: signedIn }, dir);
    server.send({ type: 'cred.lease', hold: false });
    await server.wait(() => server.received.some(m => m.type === 'status' && m.loggedIn === false));
    expect(existsSync(join(dir, 'home', 'auth.json'))).toBe(false);
    expect(existsSync(join(dir, 'codex-lease'))).toBe(false);
    server.send({ type: 'cred.lease', hold: true });
    server.send({ type: 'cred.put', kind: 'codex_auth', version: 2, sealed: await seal(bytes(auth(7)), [me.recipient]) });
    await server.wait(() => server.received.some(m => m.type === 'status' && m.loggedIn === true));
    expect(readFileSync(join(dir, 'home', 'auth.json'), 'utf8')).toBe(auth(7));
  });
});
