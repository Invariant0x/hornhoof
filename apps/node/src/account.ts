import { createHash } from 'node:crypto';
import { join } from 'node:path';
import type { Account, ProviderId } from '@hornhoof/protocol';
import type { JobUser } from './isolation.js';
import { readPrivate, runProgram } from './providers/process.js';

const text = (value: unknown, max: number): string | null => (typeof value === 'string' && value.length > 0 && value.length <= max ? value : null);
const account = (email: unknown, tier: unknown): Account => ({ email: text(email, 200), tier: text(tier, 40) });

type CodexAuth = { tokens: Record<string, unknown>; claims: Record<string, unknown> };

/* Codex's saved sign-in: its tokens, and the middle part of the id token ChatGPT gave it, which is read as it is, as its
   signature is not checked. */
function codexAuth(home: string): CodexAuth | null {
  try {
    const auth = JSON.parse(readPrivate(join(home, 'auth.json')) ?? 'null');
    const token = auth?.tokens?.id_token;
    if (typeof token !== 'string') return null;
    const parts = token.split('.');
    if (parts.length !== 3) return null;
    const claims = JSON.parse(Buffer.from(parts[1]!, 'base64url').toString('utf8'));
    return claims && typeof claims === 'object' ? { tokens: auth.tokens, claims } : null;
  } catch {
    return null;
  }
}

/* The address and the ChatGPT plan the id token names, for the screen only. */
function codexAccount(home: string): Account | null {
  const auth = codexAuth(home);
  return auth && account(auth.claims.email, (auth.claims['https://api.openai.com/auth'] as Record<string, unknown> | undefined)?.chatgpt_plan_type);
}

/* Who Codex is signed in as: the ChatGPT account its requests name and the user its id token says. Neither confirms
   itself; the provider's answer to a reading of the limits for that account does (#2149). */
export type CodexSignIn = { accountId: string | null; userId: string | null };
const said = (value: unknown): string | null => text(value, 200);

export function codexSignIn(home: string): CodexSignIn | null {
  const auth = codexAuth(home);
  const claims = (auth?.claims['https://api.openai.com/auth'] ?? {}) as Record<string, unknown>;
  return auth && { accountId: said(auth.tokens.account_id) ?? said(claims.chatgpt_account_id), userId: said(claims.chatgpt_user_id) ?? said(claims.user_id) };
}

/* The key of the account the provider said its reading of the limits is for: a hash, so its ids never leave the machine.
   None unless the saved sign-in named the same user, and no other account, before and after the reading: one that changed
   meanwhile may be what the provider answered for. */
export function confirmedAccount(accountId: string | null, before: CodexSignIn | null, after: CodexSignIn | null): string | null {
  if (!accountId || !before?.userId || JSON.stringify(before) !== JSON.stringify(after)) return null;
  if (before.accountId !== null && before.accountId !== accountId) return null;
  return createHash('sha256').update(`codex\n${accountId}\n${before.userId}`).digest('hex');
}

/* Claude Code says it in its sign-in status. With a long token it knows neither, and both are null. */
async function claudeAccount(bin: string, env: NodeJS.ProcessEnv, user: JobUser | null): Promise<Account | null> {
  const done = await runProgram({ bin, args: ['auth', 'status', '--json'], env, timeoutMs: 30_000, user });
  /* Warnings on stderr come in the same output, so the status is the object in it. */
  const json = done.output.slice(done.output.indexOf('{'), done.output.lastIndexOf('}') + 1);
  try {
    const status = JSON.parse(json);
    return status?.loggedIn === true ? account(status.email, status.subscriptionType) : null;
  } catch {
    return null;
  }
}

export async function readAccount(provider: ProviderId, home: string, env: NodeJS.ProcessEnv, bin: string = provider, user: JobUser | null = null): Promise<Account | null> {
  if (provider === 'codex') return codexAccount(home);
  if (provider === 'claude') return claudeAccount(bin, env, user);
  return null;
}
