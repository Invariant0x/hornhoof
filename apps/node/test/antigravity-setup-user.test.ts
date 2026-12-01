import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import { describe, expect, it, vi } from 'vitest';
import { antigravityAdapter } from '../src/providers/antigravity.js';
import { Tmux } from '../src/terminal/tmux.js';

/* The look at agy's first-run setup hands its folder to the agents' user, which a test that is not root may not. */
vi.mock('node:fs', async importOriginal => {
  const real = await importOriginal<typeof import('node:fs')>();
  return { ...real, lchownSync: vi.fn() };
});

/* What agy writes in its home, the agents' user must read again: agy started as root would leave it to root (#2207). */
describe("agy's first setup and the look at it", () => {
  it("start agy as the agents' user", async () => {
    const launched: string[][] = [];
    vi.spyOn(Tmux.prototype, 'launch').mockImplementation(async (_name, { command }) => {
      launched.push(command);
      throw new Error('Not started here.');
    });
    vi.spyOn(Tmux.prototype, 'stopAll').mockResolvedValue();
    const dir = mkdtempSync(join(tmpdir(), 'hh-agy-user-'));
    const agy = antigravityAdapter({ home: join(dir, 'home'), tools: join(dir, 'tools'), user: { uid: 1234, gid: 1235 }, person: () => async () => {} });

    await expect(agy.setupNeeded!()).rejects.toThrow('Not started here.');
    await expect(agy.setup!({ input: new PassThrough(), output: new PassThrough(), urlFile: join(dir, 'login-url') })).rejects.toThrow('Not started here.');

    expect(launched).toHaveLength(2);
    for (const command of launched) expect(command.slice(0, 6)).toEqual(['setpriv', '--reuid=1234', '--regid=1235', '--init-groups', '--', join(dir, 'tools', 'bin', 'agy')]);
  });
});
