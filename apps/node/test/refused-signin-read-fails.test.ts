import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, it, onTestFinished, vi } from 'vitest';
import type { ProviderAdapter } from '../src/runner.js';

/* Nothing the node reads of a sign-in throws today, so the read is made to throw here, as a read the system refuses would. */
const heldCredential = vi.hoisted(() => vi.fn((): Uint8Array | null => { throw new Error('EIO: the sign-in could not be read'); }));
vi.mock('../src/credentials.js', async importOriginal => ({ ...(await importOriginal<typeof import('../src/credentials.js')>()), heldCredential }));

const { SignInWatch } = await import('../src/refused-signin.js');

it("gives no sign-in, never an error, when the plan's sign-in cannot be read, so a turn, the node's start and its looks go on (#2473)", () => {
  const dir = mkdtempSync(join(tmpdir(), 'hh-watch-read-fails-'));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  /* The watch asks its program nothing to name the sign-in it holds. */
  const single = {} as ProviderAdapter;
  const watch = new SignInWatch({ dir, credHome: join(dir, 'home'), credUser: null, holdsSignIn: true, provider: 'claude', single });

  expect(watch.signInNow()).toBe('');
  expect(heldCredential).toHaveBeenCalledTimes(1);
});
