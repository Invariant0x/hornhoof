import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { answering, removeSocketFolder, stopCluster } from './postgres/cluster.js';

/* #2242: what the live PostgreSQL spec of the warm service does around its cluster, held here with no PostgreSQL: it never
   waits for a cluster that ended, and it removes no folder but the socket folder of its own state. */

const cleanups: (() => void)[] = [];
afterEach(() => { for (const clean of cleanups.splice(0)) clean(); });

function cluster(script = 'setInterval(() => {}, 1000)') {
  const child = spawn(process.execPath, ['-e', script], { stdio: 'ignore', detached: true });
  cleanups.push(() => { child.kill('SIGKILL'); });
  return child;
}
const never = async () => false;

describe('a cluster a test starts', () => {
  it('is waited for until it answers', async () => {
    let asked = 0;
    await answering(cluster(), async () => ++asked === 3);
    expect(asked).toBe(3);
  });

  it('is refused with its exit code when it ends before it answers', async () => {
    await expect(answering(cluster('process.exit(3)'), never)).rejects.toThrow(/PostgreSQL ended with exit 3 before it answered/);
  });

  it('is refused with the signal that killed it', async () => {
    const killed = cluster();
    killed.kill('SIGKILL');
    await expect(answering(killed, never)).rejects.toThrow(/PostgreSQL ended with SIGKILL before it answered/);
  });

  it('is stopped, and one that ended already is left at once', async () => {
    const running = cluster();
    await stopCluster(running);
    expect(running.signalCode).toBe('SIGTERM');
    const gone = cluster('process.exit(0)');
    await once(gone, 'exit');
    await stopCluster(gone);
  });
});

describe('the socket folder of a long state folder', () => {
  const socketOf = (state: string) => join(tmpdir(), `hh-pg-${createHash('sha256').update(state).digest('hex').slice(0, 12)}`);

  it('is removed when it is the one of that state', () => {
    const state = join(tmpdir(), `hh-cluster-state-${process.pid}`), folder = socketOf(state);
    mkdirSync(folder, { recursive: true, mode: 0o700 });
    removeSocketFolder(folder, state);
    expect(existsSync(folder)).toBe(false);
  });

  it('is the only folder removed: any other path the cluster names is refused and stays', () => {
    const other = mkdtempSync(join(tmpdir(), 'hh-pg-0123456789ab-'));
    cleanups.push(() => rmSync(other, { recursive: true, force: true }));
    for (const named of [other, tmpdir(), '/', '']) expect(() => removeSocketFolder(named, '/srv/state')).toThrow(/is not the socket folder/);
    expect(existsSync(other)).toBe(true);
  });
});
