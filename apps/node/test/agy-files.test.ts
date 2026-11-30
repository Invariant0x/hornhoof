import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, onTestFinished } from 'vitest';
import { AGY_OWN_FILES, agyFilesError, nodeWorkError, programStartCheck } from '../src/agy-files.js';
import { ProgramNotStarted } from '../src/runner.js';

const user = { uid: 1000, gid: 1000 };
const home = '/data/home';
/* Who owns each path, as lstat says it without following a link; a path left out is not there. */
const owners = (owned: Record<string, number>) => (path: string) => (path in owned ? { uid: owned[path]!, gid: owned[path]! } : null);
const at = (name: string) => `${home}/${name}`;

/* agy run as root once in the agents' home, by a sign-in or by hand, leaves its own files there to root, and the agents'
   user can no longer read them: agy then waits for a first setup that was done (#2207). */
describe("agy's own files in the agents' home", () => {
  it("are fine when the agents' user owns those that are there", () => {
    expect(agyFilesError(home, user, owners({ [at(AGY_OWN_FILES[0]!)]: 1000, [at(AGY_OWN_FILES[1]!)]: 1000 }))).toBeNull();
    expect(agyFilesError(home, user, owners({}))).toBeNull();
  });

  it("name each one another user owns, and have Operations move agy's folder aside as the agents' user, never chown as root", () => {
    const error = agyFilesError(home, user, owners({ [at('.gemini/antigravity-cli/jetski_state.pbtxt')]: 0, [at('.gemini/antigravity-cli/cache')]: 0, [at('.gemini/antigravity-cli/updater')]: 1000 }));
    expect(error).toContain(at('.gemini/antigravity-cli/jetski_state.pbtxt'));
    expect(error).toContain(at('.gemini/antigravity-cli/cache'));
    expect(error).not.toContain(at('.gemini/antigravity-cli/updater'));
    /* A chown by root, even after ls -ld, goes through a folder of the path the agents' user swapped for a link meanwhile. */
    expect(error).not.toContain('chown');
    expect(error).toContain(`setpriv --reuid=1000 --regid=1000 --clear-groups -- mv -T -- ${at('.gemini')} ${at('.gemini')}.root-owned`);
  });

  it('never send Operations to change an owner through a folder of agy that is a link out of the home', () => {
    /* lstat of the file goes through the link above it, and sees what it points at, which root owns. */
    const ownerOf = (path: string) => (path === at('.gemini/antigravity-cli') ? { uid: 1000, gid: 1000, link: true } : path === at('.gemini/antigravity-cli/cache') ? { uid: 0, gid: 0 } : null);
    const error = agyFilesError(home, user, ownerOf);
    expect(error).toContain(`${at('.gemini/antigravity-cli')}.`);
    expect(error).toContain('change no owner through it');
    expect(error).toContain('unlink');
    expect(error).not.toContain('chown');
    expect(() => programStartCheck(home, 'antigravity', user, ownerOf)()).toThrow(/is a link/);
  });

  it('see a link above them on the disk itself', () => {
    const root = mkdtempSync(join(tmpdir(), 'hh-agy-files-'));
    onTestFinished(() => rmSync(root, { recursive: true, force: true }));
    const elsewhere = join(root, 'elsewhere'), agents = join(root, 'home');
    mkdirSync(join(elsewhere, 'cache'), { recursive: true });
    writeFileSync(join(elsewhere, 'jetski_state.pbtxt'), 'state\n');
    mkdirSync(join(agents, '.gemini'), { recursive: true });
    symlinkSync(elsewhere, join(agents, '.gemini', 'antigravity-cli'));
    /* Another user than the one who made these files, as root is to the agents' user. */
    const error = agyFilesError(agents, { uid: process.getuid!() + 1, gid: process.getgid!() + 1 });
    expect(error).toContain(join(agents, '.gemini', 'antigravity-cli'));
    expect(error).not.toContain('chown');
  });

  it('look at the four paths agy writes first, each by itself and not inside', () => {
    expect([...AGY_OWN_FILES]).toEqual(['.gemini/antigravity-cli/jetski_state.pbtxt', '.gemini/antigravity-cli/cache', '.gemini/antigravity-cli/updater', '.gemini/antigravity-cli/last_check.timestamp']);
  });
});

describe('why a node cannot work', () => {
  const work = async () => null;
  it("says the work folder's trouble first, then agy's files, only for an agy plan that runs its agents as another user", async () => {
    const rootOwned = owners({ [at('.gemini/antigravity-cli/jetski_state.pbtxt')]: 0 });
    expect(await nodeWorkError({ home, provider: 'antigravity', user, work: async () => 'The work folder is a link.', ownerOf: rootOwned })).toBe('The work folder is a link.');
    expect(await nodeWorkError({ home, provider: 'antigravity', user, work, ownerOf: rootOwned })).toContain('jetski_state.pbtxt');
    expect(await nodeWorkError({ home, provider: 'antigravity', user: null, work, ownerOf: rootOwned })).toBeNull();
    expect(await nodeWorkError({ home, provider: 'claude', user, work, ownerOf: rootOwned })).toBeNull();
  });
});

describe('the check before a turn starts its program', () => {
  it("keeps agy from starting while another user owns its own files, and checks nothing for other programs or agents run as the node", () => {
    const rootOwned = owners({ [at('.gemini/antigravity-cli/cache')]: 0 });
    expect(() => programStartCheck(home, 'antigravity', user, rootOwned)()).toThrow(ProgramNotStarted);
    expect(() => programStartCheck(home, 'antigravity', user, rootOwned)()).toThrow(/cache/);
    expect(() => programStartCheck(home, 'antigravity', user, owners({}))()).not.toThrow();
    expect(() => programStartCheck(home, 'claude', user, rootOwned)()).not.toThrow();
    expect(() => programStartCheck(home, 'antigravity', null, rootOwned)()).not.toThrow();
  });
});
