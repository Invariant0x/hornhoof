import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { applyCredential, refusedSignIn } from '../src/credentials.js';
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

/* #2424: the mark of a refused sign-in outlives a restart of the node, as after an update, and goes with the first turn that
   succeeds, a recheck the provider passes, or another sign-in. */
describe('a refused sign-in kept for a restart (#2424)', () => {
  const OTHER = 'sk-ant-oat01-' + 'd'.repeat(40);
  const ok = { ok: true, sessionId: null, result: 'OK', output: 'OK', error: null, limits: null } as const;
  function node() {
    const dir = mkdtempSync(join(tmpdir(), 'hh-watch-kept-'));
    onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
    const home = join(dir, 'home');
    applyCredential(dir, home, 'claude_token', bytes(TOKEN));
    const oneCall = vi.fn(async () => ok);
    const watch = () => new SignInWatch({ dir, credHome: home, credUser: null, holdsSignIn: true, provider: 'claude', single: baseAdapter({ oneCall }) });
    /* The provider refused the sign-in, and the node starts again. */
    watch().noteRefused();
    expect(refusedSignIn(dir)).toMatch(/^[0-9a-f]{64}$/);
    return { dir, home, oneCall, watch, again: watch() };
  }

  it('stays signed out on it after a restart, and asks the provider nothing as it starts', async () => {
    const n = node();
    expect(await n.again.signedInHere()).toBe(false);
    await n.again.beforeRecheck();
    expect(n.oneCall).not.toHaveBeenCalled();
    expect(refusedSignIn(n.dir)).not.toBeNull();
  });

  it('takes the kept mark away with the first turn that succeeds', async () => {
    const n = node();
    expect(await n.again.noteTurnSucceeded()).toBe(true);
    expect(refusedSignIn(n.dir)).toBeNull();
    expect(await n.again.signedInHere()).toBe(true);
    expect(await n.watch().signedInHere()).toBe(true);
  });

  it('takes the kept mark away with a recheck the provider passes', async () => {
    const n = node();
    expect(await n.again.checkNow()).toBe(true);
    expect(n.oneCall).toHaveBeenCalledTimes(1);
    expect(refusedSignIn(n.dir)).toBeNull();
    expect(await n.watch().signedInHere()).toBe(true);
  });

  it('marks the sign-in a refused turn started on, and looks afresh at one that came while the turn ran', async () => {
    const n = node();
    /* The kept mark goes with another sign-in; the turn on it is refused, so the node marks that one. */
    applyCredential(n.dir, n.home, 'claude_token', bytes(OTHER));
    const startedOn = n.again.signInNow();
    expect(await n.again.refusedOn(startedOn)).toBe(false);
    expect(refusedSignIn(n.dir)).toBe(startedOn);
    expect(await n.watch().signedInHere()).toBe(false);
    /* A turn that started on the refused sign-in is refused again while a new one came meanwhile: the node takes the new. */
    applyCredential(n.dir, n.home, 'claude_token', bytes(TOKEN));
    expect(await n.again.refusedOn(startedOn)).toBe(true);
    expect(refusedSignIn(n.dir)).toBeNull();
  });

  it('takes the kept mark away once another sign-in comes', async () => {
    const n = node();
    applyCredential(n.dir, n.home, 'claude_token', bytes(OTHER));
    expect(await n.again.signedInHere()).toBe(true);
    expect(refusedSignIn(n.dir)).toBeNull();
    expect(n.oneCall).not.toHaveBeenCalled();
  });
});
