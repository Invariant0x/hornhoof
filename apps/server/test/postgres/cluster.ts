/* What a spec does around a PostgreSQL cluster it starts (#2242): it waits no longer than the cluster lives, and of the
   paths a cluster's own words name it removes only the socket folder of its state. */
import type { ChildProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

/* How a process ended, or null while it runs. */
const ending = (process: ChildProcess) => process.signalCode ?? (process.exitCode === null ? null : `exit ${process.exitCode}`);

/* Until ready says the cluster answers; one that ends first never will. */
export async function answering(cluster: ChildProcess, ready: () => Promise<boolean>): Promise<void> {
  while (!(await ready())) {
    const ended = ending(cluster);
    if (ended) throw new Error(`PostgreSQL ended with ${ended} before it answered.`);
    await new Promise(resolve => setTimeout(resolve, 100));
  }
}

/* Stops a cluster started as the leader of its own group, and waits for it; one that ended is left. */
export async function stopCluster(cluster: ChildProcess): Promise<void> {
  if (ending(cluster)) return;
  const ended = once(cluster, 'exit');
  process.kill(-cluster.pid!, 'SIGTERM');
  await ended;
}

/* The folder test/warm/postgres.mjs makes in the temp folder for the socket of a state whose own path is too long for one. */
export function removeSocketFolder(folder: string, state: string): void {
  if (folder !== join(tmpdir(), `hh-pg-${createHash('sha256').update(state).digest('hex').slice(0, 12)}`)) throw new Error(`${folder} is not the socket folder of ${state}.`);
  rmSync(folder, { recursive: true, force: true });
}
