import { lstatSync } from 'node:fs';
import { join } from 'node:path';
import type { ProviderId } from '@hornhoof/protocol';
import type { JobUser } from './isolation.js';
import { ProgramNotStarted } from './runner.js';

/* What agy writes in its home on its first start, which it must read again on every start after. agy started as root there
   once, by a sign-in or by hand, leaves them to root: the agents' user then cannot read them, and agy waits for a first
   setup that was done (#2207). The node looks at each one itself, as lstat sees it, never inside or through a link. */
export const AGY_OWN_FILES = [
  '.gemini/antigravity-cli/jetski_state.pbtxt',
  '.gemini/antigravity-cli/cache',
  '.gemini/antigravity-cli/updater',
  '.gemini/antigravity-cli/last_check.timestamp',
] as const;

type Owner = { uid: number; gid: number };
export type OwnerOf = (path: string) => Owner | null;

const ownerOfPath: OwnerOf = path => {
  try {
    const st = lstatSync(path);
    return { uid: st.uid, gid: st.gid };
  } catch {
    return null;
  }
};

/* Which of agy's own files in the agents' home another user owns, and how Operations gives them back; null when none.
   The node only says so: as root it changes nothing in a home its agents can put links in. */
export function agyFilesError(home: string, user: JobUser, ownerOf: OwnerOf = ownerOfPath): string | null {
  const foreign = AGY_OWN_FILES.map(name => join(home, name)).filter(path => {
    const owner = ownerOf(path);
    return owner !== null && owner.uid !== user.uid;
  });
  if (!foreign.length) return null;
  return (
    `Antigravity CLI cannot read its own files, which belong to another user than the agents' user ${user.uid}: ${foreign.join(', ')}. ` +
    `Operations: check that no link is among them, then give them back on this machine with chown -R ${user.uid}:${user.gid} on each.`
  );
}

type WorkCheck = { home: string; provider: ProviderId; user: JobUser | null; work: () => Promise<string | null>; ownerOf?: OwnerOf };

/* Why the node cannot take turns now: its work folder first, then, for agy run as the agents' user, agy's own files. */
export async function nodeWorkError({ home, provider, user, work, ownerOf = ownerOfPath }: WorkCheck): Promise<string | null> {
  const folder = await work();
  if (folder) return folder;
  return provider === 'antigravity' && user ? agyFilesError(home, user, ownerOf) : null;
}

/* What a turn of the plan checks before its program starts: for agy run as the agents' user, that agy can use its own
   files. When it cannot, the turn ends before agy starts and the node says why as its work error, so Operations hear of it
   in a case and the node takes no turn until the files are back. */
export function programStartCheck(home: string, provider: ProviderId, user: JobUser | null, ownerOf: OwnerOf = ownerOfPath): () => void {
  if (provider !== 'antigravity' || !user) return () => {};
  return () => {
    const foreign = agyFilesError(home, user, ownerOf);
    if (foreign) throw new ProgramNotStarted(foreign);
  };
}
