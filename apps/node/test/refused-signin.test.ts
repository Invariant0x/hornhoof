import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { applyCredential } from '../src/credentials.js';
import { claudeProgram } from '../src/providers/claude-terminal.js';
import { SignInWatch } from '../src/refused-signin.js';
import type { ProviderAdapter } from '../src/runner.js';

const TOKEN = 'sk-ant-oat01-' + 'c'.repeat(40);
const bytes = (s: string) => new TextEncoder().encode(s);

function baseAdapter(overrides: Partial<ProviderAdapter> = {}): ProviderAdapter {
  return {
    install: async () => {},
    loggedIn: async () => true,
    login: async () => {},
    secrets: async () => [],
    run: async () => ({ ok: true, sessionId: null, result: '', output: '', error: null, limits: null }),
    ...overrides,
  };
}

describe('SignInWatch', () => {
  it('rechecks a refused sign-in with exponential backoff and clears it once the provider accepts oneCall', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-watch-'));
    const home = join(dir, 'home');
    applyCredential(dir, home, 'claude_token', bytes(TOKEN));
    let providerHealthy = false;
    const oneCall = vi.fn(async () =>
      providerHealthy
        ? ({ ok: true, sessionId: null, result: 'OK', output: 'OK', error: null, limits: null } as const)
        : ({ ok: false, sessionId: null, result: '', output: 'oauth_org_not_allowed', error: 'not_logged_in', limits: null } as const),
    );
    const watch = new SignInWatch({
      dir,
      credHome: home,
      credUser: null,
      holdsSignIn: true,
      provider: 'claude',
      single: baseAdapter({ oneCall }),
    });

    watch.noteRefused();
    expect(await watch.signedInHere()).toBe(false);

    /* First probe fires after 6 periodic looks and backs off to 12 while the provider still refuses it. */
    for (let i = 0; i < 5; i++) await watch.beforeRecheck();
    expect(oneCall).not.toHaveBeenCalled();
    await watch.beforeRecheck();
    expect(oneCall).toHaveBeenCalledTimes(1);
    expect(await watch.signedInHere()).toBe(false);

    for (let i = 0; i < 11; i++) await watch.beforeRecheck();
    expect(oneCall).toHaveBeenCalledTimes(1);
    providerHealthy = true;
    await watch.beforeRecheck();
    expect(oneCall).toHaveBeenCalledTimes(2);
    expect(await watch.signedInHere()).toBe(true);
  });

  it('probes on an explicit checkNow retry and clears a transient refusal when oneCall succeeds or is absent', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-watch-now-'));
    const home = join(dir, 'home');
    applyCredential(dir, home, 'claude_token', bytes(TOKEN));
    let ok = false;
    const watch = new SignInWatch({
      dir,
      credHome: home,
      credUser: null,
      holdsSignIn: true,
      provider: 'claude',
      single: baseAdapter({
        oneCall: async () => ({ ok, sessionId: null, result: '', output: '', error: ok ? null : 'not_logged_in', limits: null }),
      }),
    });

    watch.noteRefused();
    expect(await watch.checkNow()).toBe(false);
    expect(await watch.signedInHere()).toBe(false);
    ok = true;
    expect(await watch.checkNow()).toBe(true);
    expect(await watch.signedInHere()).toBe(true);

    const withoutOneCall = new SignInWatch({
      dir,
      credHome: home,
      credUser: null,
      holdsSignIn: true,
      provider: 'claude',
      single: baseAdapter(),
    });
    withoutOneCall.noteRefused();
    expect(await withoutOneCall.signedInHere()).toBe(false);
    expect(await withoutOneCall.checkNow()).toBe(true);
    withoutOneCall.stop();
    expect(await withoutOneCall.checkNow()).toBe(false);
  });

  it('restores a deleted Claude token file on disk from a live terminal session, and drops dead sessions', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-watch-live-'));
    const home = join(dir, 'home');
    const tokenFile = join(home, 'claude-oauth-token');
    applyCredential(dir, home, 'claude_token', bytes(TOKEN));
    let live = ['agent-1'];
    const watch = new SignInWatch({
      dir,
      credHome: home,
      credUser: null,
      holdsSignIn: true,
      provider: 'claude',
      single: baseAdapter({ loggedIn: async () => existsSync(tokenFile) }),
      livePrograms: async () => live,
    });

    const wrapped = watch.programFor('agent-1', claudeProgram);
    const spec = wrapped.launch({
      bin: '/usr/bin/claude',
      home,
      workDir: dir,
      sessionId: null,
      model: null,
      instructionsFile: null,
      urls: {
        hookUrl: 'http://127.0.0.1:1/hook',
        attachUrl: 'http://127.0.0.1:1/attach',
        mcpUrl: 'http://127.0.0.1:1/mcp/s',
        mcpAddress: 'http://127.0.0.1:1/mcp',
        secret: 's',
      },
    });
    expect(spec.env.CLAUDE_CODE_OAUTH_TOKEN).toBe(TOKEN);

    /* File deleted while agent-1 is still live: the next check puts it back with 0600 permissions. */
    rmSync(tokenFile);
    expect(existsSync(tokenFile)).toBe(false);
    await watch.beforeRecheck();
    expect(existsSync(tokenFile)).toBe(true);
    expect(readFileSync(tokenFile, 'utf8').trim()).toBe(TOKEN);
    expect(statSync(tokenFile).mode & 0o777).toBe(0o600);
    expect(await watch.signedInHere()).toBe(true);

    /* A turn that succeeds clears an old refusal and restores a missing file too. */
    watch.noteRefused();
    rmSync(tokenFile);
    expect(await watch.noteTurnSucceeded()).toBe(true);
    expect(existsSync(tokenFile)).toBe(true);
    expect(await watch.signedInHere()).toBe(true);

    /* Once no session is alive, a deleted file stays deleted. */
    live = [];
    rmSync(tokenFile);
    await watch.beforeRecheck();
    expect(existsSync(tokenFile)).toBe(false);
    expect(await watch.signedInHere()).toBe(false);
  });
});
