import { mkdtempSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, onTestFinished } from 'vitest';
import { WebSocketServer } from 'ws';
import { codexSignIn, confirmedAccount, readAccount } from '../src/account.js';
import { runNode } from '../src/main.js';
import { claudeAdapter } from '../src/providers/claude.js';
import type { ProviderAdapter } from '../src/runner.js';
import { writeState } from '../src/state.js';
import { eventually } from '../../../test-support/eventually.mjs';
import { testPort } from '../../../test-support/ports.mjs';

const FAKE_CLAUDE = fileURLToPath(new URL('./fakes/claude', import.meta.url));
const PATH = process.env.PATH ?? '';
const jwt = (payload: object) => ['{"alg":"none"}', JSON.stringify(payload)].map(s => Buffer.from(s).toString('base64url')).join('.') + '.c2ln';
const codexHome = (idToken: string) => {
  const home = mkdtempSync(join(tmpdir(), 'hh-account-'));
  writeFileSync(join(home, 'auth.json'), JSON.stringify({ tokens: { id_token: idToken, access_token: 'a', refresh_token: 'r' } }));
  return home;
};

describe('the account a plan runs on', () => {
  it('for Codex is the address and plan in the sign-in token Codex keeps', async () => {
    const home = codexHome(jwt({ email: 'x@y.z', 'https://api.openai.com/auth': { chatgpt_plan_type: 'free' } }));
    expect(await readAccount('codex', home, {})).toEqual({ email: 'x@y.z', tier: 'free' });
  });

  it('for Codex is unknown without a sign-in or with a token that is not one', async () => {
    expect(await readAccount('codex', codexHome('not-a-token'), {})).toBeNull();
    expect(await readAccount('codex', codexHome(jwt({ email: 42 })), {})).toEqual({ email: null, tier: null });
    expect(await readAccount('codex', mkdtempSync(join(tmpdir(), 'hh-account-')), {})).toBeNull();
  });

  it('for Claude Code is what its sign-in status says, and nothing more with a long token', async () => {
    const home = mkdtempSync(join(tmpdir(), 'hh-account-'));
    const plan = claudeAdapter({ home, tools: home, bin: FAKE_CLAUDE, mode: 'plan' });
    expect(await plan.account?.()).toEqual({ email: 'x@y.z', tier: 'max' });
    writeFileSync(join(home, 'claude-oauth-token'), 'sk-ant-oat01-' + 'a'.repeat(40) + '\n');
    expect(await plan.account?.()).toEqual({ email: null, tier: null });
    expect(await readAccount('kimi', home, { PATH })).toBeNull();
  });

  it('goes out with the hello and again once a sign-in came', async () => {
    const server = new WebSocketServer({ port: await testPort(), host: '127.0.0.1' });
    onTestFinished(() => server.close());
    await new Promise(r => server.once('listening', r));
    const received: { type: string; [k: string]: unknown }[] = [];
    server.on('connection', s => s.on('message', data => received.push(JSON.parse(String(data)))));
    const dir = mkdtempSync(join(tmpdir(), 'hh-account-'));
    writeState(dir, { server: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, subscriptionId: 's1', provider: 'claude', key: 'node-key-1234567890' });
    let account = { email: 'x@y.z', tier: 'pro' };
    const adapter: ProviderAdapter = {
      install: async () => {},
      loggedIn: async () => true,
      login: async () => {},
      secrets: async () => [],
      account: async () => account,
      run: async () => ({ ok: true, sessionId: null, result: '', output: '', error: null, limits: null }),
    };
    const running = await runNode({ dir, adapter, log: () => {} });
    onTestFinished(() => running.stop());
    await eventually(() => received.some(m => m.type === 'hello'));
    expect(received.find(m => m.type === 'hello')).toMatchObject({ account: { email: 'x@y.z', tier: 'pro' } });
    account = { email: 'x@y.z', tier: 'max' };
    const [socket] = [...server.clients];
    socket!.send(JSON.stringify({ type: 'cred.lease', hold: false }));
    await eventually(() => received.some(m => m.type === 'status' && (m.account as { tier?: string } | undefined)?.tier === 'max'));
  });
});

/* #2149: the account Codex is signed in as, which its provider confirms in an answer to a reading of the limits. The node
   keys an account by a hash of the account the provider named and the user of the sign-in, so two people of one workspace
   are two accounts, and no id leaves the machine. Synthetic ids. */
describe('the account Codex is signed in as (#2149)', () => {
  const signedIn = (claims: object, accountId?: string) => {
    const home = mkdtempSync(join(tmpdir(), 'hh-account-'));
    writeFileSync(join(home, 'auth.json'), JSON.stringify({ tokens: { id_token: jwt(claims), access_token: 'a', refresh_token: 'r', ...(accountId ? { account_id: accountId } : {}) } }));
    return home;
  };

  it('names the account its requests go to and the user its token says, and nothing without a sign-in', () => {
    expect(codexSignIn(signedIn({ 'https://api.openai.com/auth': { chatgpt_user_id: 'user-1', chatgpt_account_id: 'acct-in-token' } }, 'acct-1'))).toEqual({ accountId: 'acct-1', userId: 'user-1' });
    expect(codexSignIn(signedIn({ 'https://api.openai.com/auth': { user_id: 'user-2', chatgpt_account_id: 'acct-2' } }))).toEqual({ accountId: 'acct-2', userId: 'user-2' });
    expect(codexSignIn(signedIn({ email: 'x@y.z' }))).toEqual({ accountId: null, userId: null });
    expect(codexSignIn(codexHome('not-a-token'))).toBeNull();
  });

  it('keys only an account the provider answered for, of the same user before and after the reading, by a hash', () => {
    const one = { accountId: 'acct-1', userId: 'user-1' };
    const key = confirmedAccount('acct-1', one, { ...one })!;
    expect(key).toMatch(/^[0-9a-f]{64}$/);
    expect(confirmedAccount('acct-1', { accountId: null, userId: 'user-1' }, { accountId: null, userId: 'user-1' })).toBe(key);
    /* Another user of the same workspace is another account. */
    expect(confirmedAccount('acct-1', { accountId: 'acct-1', userId: 'user-2' }, { accountId: 'acct-1', userId: 'user-2' })).not.toBe(key);
    /* The provider named no account, or another than the sign-in, or the sign-in changed meanwhile, or names no user. */
    expect(confirmedAccount(null, one, one)).toBeNull();
    expect(confirmedAccount('acct-2', one, one)).toBeNull();
    expect(confirmedAccount('acct-1', one, { accountId: 'acct-1', userId: 'user-3' })).toBeNull();
    expect(confirmedAccount('acct-1', one, null)).toBeNull();
    expect(confirmedAccount('acct-1', { accountId: 'acct-1', userId: null }, { accountId: 'acct-1', userId: null })).toBeNull();
  });
});

