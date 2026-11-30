import { describe, expect, it } from 'vitest';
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

  it('name each one another user owns, and how Operations gives them back', () => {
    const error = agyFilesError(home, user, owners({ [at('.gemini/antigravity-cli/jetski_state.pbtxt')]: 0, [at('.gemini/antigravity-cli/cache')]: 0, [at('.gemini/antigravity-cli/updater')]: 1000 }));
    expect(error).toContain(at('.gemini/antigravity-cli/jetski_state.pbtxt'));
    expect(error).toContain(at('.gemini/antigravity-cli/cache'));
    expect(error).not.toContain(at('.gemini/antigravity-cli/updater'));
    expect(error).toContain('chown -R 1000:1000');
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
