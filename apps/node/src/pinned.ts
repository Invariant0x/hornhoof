import { closeSync, constants, fstatSync, openSync, realpathSync, type Stats } from 'node:fs';

/* A folder the node walks as root while it is still the real folder it looked at: where it really is, and which one. A
   program of another user that may write in a folder above could swap it for a link, so the node opens it without following
   one and checks it again before it goes on (#2457, #2459). root: a place the node walks from, which may be reached by a link of
   the system's own, as /tmp may be. */
export type PinnedFolder = { path: string; real: string; dev: number; ino: number; root?: true };

export function pinRoot(place: string): PinnedFolder | null {
  try {
    const real = realpathSync(place);
    const pinned = pinFolder(real, real);
    return pinned && { ...pinned, path: place, root: true };
  } catch {
    return null;
  }
}

/* The folder at path, where it is still the real folder expectedReal, and the very one seen where expected names it. */
export function pinFolder(path: string, expectedReal: string, expected?: Pick<Stats, 'dev' | 'ino'>): PinnedFolder | null {
  let fd: number | null = null;
  try {
    fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_DIRECTORY);
    const st = fstatSync(fd);
    const real = realpathSync(path);
    return folderMatches(st, real, expectedReal, expected) ? { path, real, dev: st.dev, ino: st.ino } : null;
  } catch {
    return null;
  } finally {
    if (fd !== null) closeSync(fd);
  }
}

const folderMatches = (st: Stats, real: string, expectedReal: string, expected?: Pick<Stats, 'dev' | 'ino'>): boolean =>
  st.isDirectory() && real === expectedReal && (expected === undefined || (st.dev === expected.dev && st.ino === expected.ino));

/* Whether a pinned folder is still the one it was where it was: as its real place takes in every folder above it, a folder
   above swapped for a link moves it too. */
export const intactOne = (one: PinnedFolder): boolean => {
  const checked = one.root ? pinRoot(one.path) : pinFolder(one.path, one.real);
  return checked !== null && checked.real === one.real && checked.dev === one.dev && checked.ino === one.ino;
};

export const chainIntact = (chain: readonly PinnedFolder[]): boolean => chain.every(intactOne);
