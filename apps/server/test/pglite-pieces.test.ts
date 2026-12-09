import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { prune } from './warm/pglite-build.js';

/* #2242: a run's piece of the machine's PGlite template marks the template it reads, so the clean-up of a later build leaves
   it, and a template that is gone is built again by the node, under its build's lock, never while a piece is made. */

const SCRIPT = fileURLToPath(new URL('./warm/pglite.mjs', import.meta.url));
const SERVER = fileURLToPath(new URL('..', import.meta.url));
const PIECE = 'hh_0123456789ab';
const digest = (n: number) => String(n).repeat(64);

const made: string[] = [];
afterEach(() => { for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true }); });

/* The service's folder of a machine, with templates built so many days ago. */
function state(...days: number[]) {
  const dir = mkdtempSync(join(tmpdir(), 'hh-pglite-state-'));
  made.push(dir);
  const builds = join(dir, 'pglite');
  days.forEach((ago, i) => {
    const template = join(builds, digest(i + 1)), at = new Date(Date.now() - ago * 86_400_000);
    mkdirSync(template, { recursive: true });
    writeFileSync(join(template, 'READY.json'), '{}');
    utimesSync(template, at, at);
  });
  /* The script as the node runs it: the words it does not use for a step stay as the declaration writes them. */
  const run = (what: string, which = '{digest}', piece = '{piece}') =>
    execFileSync(process.execPath, [SCRIPT, what, dir, which, piece], { cwd: SERVER, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  return { dir, builds, run, left: () => readdirSync(builds).sort() };
}

describe('the pieces of the machine PGlite template', () => {
  it('mark the template a run reads until the run drops its piece', () => {
    const s = state(9);
    expect(s.run('create', digest(1), PIECE)).toBe(`HH_PGLITE_TEMPLATE=${join(s.builds, digest(1))}\n`);
    expect(s.run('list')).toBe(`${PIECE}\n`);
    expect(Date.now() - statSync(join(s.builds, digest(1))).mtimeMs).toBeLessThan(86_400_000);
    s.run('drop', '{digest}', PIECE);
    expect(s.run('list')).toBe('');
  });

  it('build nothing: a template that is gone is said to be, for the node to build again', () => {
    const s = state();
    expect(() => s.run('create', digest(1), PIECE)).toThrow(/The PGlite template 1{64} is gone/);
    expect(existsSync(join(s.builds, digest(1)))).toBe(false);
  });

  it('refuse a piece or a digest that is no name of the node', () => {
    const s = state(1);
    expect(() => s.run('create', digest(1), '../outside')).toThrow(/Not a piece/);
    expect(() => s.run('create', '../..', PIECE)).toThrow(/Not a digest/);
    expect(() => s.run('drop', '{digest}', '../../pglite')).toThrow(/Not a piece/);
    expect(s.left()).toEqual([digest(1)]);
  });
});

describe('the clean-up of the PGlite templates', () => {
  it('keeps the one just made, those pieces hold, and of the others the latest used', () => {
    const s = state(9, 8, 5, 4, 3, 2, 1);
    s.run('create', digest(1), PIECE);
    const old = new Date(Date.now() - 9 * 86_400_000);
    utimesSync(join(s.builds, digest(1)), old, old);
    prune(s.builds, digest(2));
    expect(s.left()).toEqual([1, 2, 4, 5, 6, 7].map(digest));
  });

  it('puts back a template a piece marked while it was being taken away', () => {
    const s = state(9, 5, 4, 3, 2, 1);
    let asked = 0;
    prune(s.builds, digest(6), () => new Set(++asked > 1 ? [digest(1)] : []));
    expect(s.left()).toEqual([1, 2, 3, 4, 5, 6].map(digest));
  });
});
