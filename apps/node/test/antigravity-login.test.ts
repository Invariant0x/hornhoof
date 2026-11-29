import { mkdirSync, mkdtempSync, realpathSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { antigravityAdapter, giveAgyBack, ownTerminal } from '../src/providers/antigravity.js';
import { Tmux, type Launch } from '../src/terminal/tmux.js';

/* What the node handed to another user. This test may not, so it records them. */
const handed = vi.hoisted(() => [] as string[]);
vi.mock('node:fs', async importOriginal => {
  const real = await importOriginal<typeof import('node:fs')>();
  return { ...real, lchownSync: (path: string) => void handed.push(String(path)) };
});

afterEach(() => vi.restoreAllMocks());

it("shows agy's terms only on the terminal of the person who runs the install command", () => {
  const tty = Object.assign(new PassThrough(), { isTTY: true });
  expect(ownTerminal(tty, tty)).toBe(true);
  expect(ownTerminal(new PassThrough(), tty)).toBe(false);
  const pipe = new PassThrough();
  expect(ownTerminal(pipe, pipe)).toBe(false);
});

/* A user this test is not: every file it made is someone else's to that user, as root's files are to the agents' user. */
const other = { uid: process.getuid!() + 1, gid: process.getgid!() + 1 };
const tmp = () => realpathSync(mkdtempSync(join(tmpdir(), 'hh-agy-')));

/* An agents' home where agy once ran as root, with links an agent could leave to a file outside it. */
function rootsHome() {
  const home = tmp();
  const outside = tmp();
  writeFileSync(join(outside, 'secret'), '');
  const agy = join(home, '.gemini', 'antigravity-cli');
  mkdirSync(join(agy, 'brain', 'c1'), { recursive: true });
  writeFileSync(join(agy, 'jetski_state.pbtxt'), '');
  writeFileSync(join(agy, 'brain', 'c1', 'transcript.jsonl'), '');
  symlinkSync(outside, join(agy, 'linked'));
  mkdirSync(join(home, '.cache', 'antigravity'), { recursive: true });
  writeFileSync(join(home, '.cache', 'antigravity', 'blob'), '');
  symlinkSync(outside, join(home, '.cache', 'linked'));
  mkdirSync(join(home, 'work'));
  writeFileSync(join(home, 'work', 'own.txt'), '');
  return { home, outside, state: join(agy, 'jetski_state.pbtxt') };
}

describe("agy's state in the agents' home", () => {
  it("is given back to the agents' user when it is not theirs, within the home and never through a link", () => {
    const { home, outside, state } = rootsHome();
    handed.length = 0;
    giveAgyBack(home, other);
    expect(handed).toEqual(expect.arrayContaining([
      join(home, '.gemini'),
      join(home, '.gemini', 'antigravity-cli'),
      state,
      join(home, '.gemini', 'antigravity-cli', 'brain', 'c1', 'transcript.jsonl'),
      join(home, '.cache'),
      join(home, '.cache', 'antigravity'),
      join(home, '.cache', 'antigravity', 'blob'),
    ]));
    expect(handed.every(path => path.startsWith(home + '/'))).toBe(true);
    expect(handed.some(path => path.startsWith(outside) || path.endsWith('linked') || path.startsWith(join(home, 'work')))).toBe(false);
  });

  it('is left as it is when it is already theirs, and on a node that runs no agents as another user', () => {
    const { home } = rootsHome();
    handed.length = 0;
    giveAgyBack(home, { uid: process.getuid!(), gid: process.getgid!() });
    giveAgyBack(home, null);
    expect(handed).toEqual([]);
  });
});

describe("agy's first setup and the look at it", () => {
  it("run agy as the agents' user, as a turn does, and give its state back to them first", async () => {
    const { home, state } = rootsHome();
    const launched: string[][] = [];
    vi.spyOn(Tmux.prototype, 'launch').mockImplementation(async (_name: string, launch: Launch) => void launched.push(launch.command));
    vi.spyOn(Tmux.prototype, 'alive').mockResolvedValue(false);
    vi.spyOn(Tmux.prototype, 'screen').mockResolvedValue('Terms of Service & Data Use\n > [x] Yes, I agree\n [Previous]      [Done]');
    vi.spyOn(Tmux.prototype, 'keys').mockResolvedValue();
    vi.spyOn(Tmux.prototype, 'stopAll').mockResolvedValue();
    const agy = antigravityAdapter({ home, tools: tmp(), bin: 'agy', user: other, person: () => async () => {} });

    handed.length = 0;
    expect(await agy.setupNeeded!()).toBe(false);
    expect(handed).toContain(state);

    handed.length = 0;
    await agy.setup!({ input: new PassThrough(), output: new PassThrough(), urlFile: join(tmp(), 'login-url') });
    expect(handed).toContain(state);

    /* The look, the setup and the look after it. */
    expect(launched).toHaveLength(3);
    for (const command of launched) expect(command.slice(0, 6)).toEqual(['setpriv', `--reuid=${other.uid}`, `--regid=${other.gid}`, '--init-groups', '--', 'agy']);
  });
});
