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

type Owner = { uid: number; gid: number; link?: boolean };
export type OwnerOf = (path: string) => Owner | null;

/* The folders that hold agy's own files in the home. lstat of a file looks at the file itself but goes through a link
   above it, so each of these is looked at by itself too. */
export const AGY_FOLDERS = ['.gemini', '.gemini/antigravity-cli'] as const;

const ownerOfPath: OwnerOf = path => {
  try {
    const st = lstatSync(path);
    return { uid: st.uid, gid: st.gid, link: st.isSymbolicLink() };
  } catch {
    return null;
  }
};

/* Which of agy's own files in the agents' home another user owns, and what Operations does then; null when none. Neither
   the node nor Operations changes an owner there as root: the agents' user can swap any folder of their home for a link
   between a look and a chown, even one in the middle of the path a person types, and the chown would hand them whatever
   the link points at. The agents' user moves agy's folder aside instead, which takes nothing that is not theirs, and agy
   makes it anew. A folder of agy's that is a link leads out of the home: unlink takes the link only. */
export function agyFilesError(home: string, user: JobUser, ownerOf: OwnerOf = ownerOfPath): string | null {
  const links = AGY_FOLDERS.map(name => join(home, name)).filter(path => ownerOf(path)?.link === true);
  if (links.length) {
    return (
      `Antigravity CLI keeps its files in a folder of the agents' home that is a link: ${links.join(', ')}. ` +
      `Operations: change no owner through it. Remove the link on this machine with unlink, which takes the link only, and agy makes its folder again on its next start.`
    );
  }
  const foreign = AGY_OWN_FILES.map(name => join(home, name)).filter(path => {
    const owner = ownerOf(path);
    return owner !== null && owner.uid !== user.uid;
  });
  if (!foreign.length) return null;
  const gemini = join(home, AGY_FOLDERS[0]);
  return (
    `Antigravity CLI cannot read its own files, which belong to another user than the agents' user ${user.uid}: ${foreign.join(', ')}. ` +
    `Operations: change no owner in the agents' home as root, as the agents' user can swap a folder there for a link at any moment. ` +
    `Move agy's folder aside as the agents' user instead, in this machine's node: setpriv --reuid=${user.uid} --regid=${user.gid} --clear-groups -- mv -T -- ${gemini} ${gemini}.root-owned. ` +
    `agy makes its folder anew on its next start, and Antigravity is signed in again on this machine.`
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
