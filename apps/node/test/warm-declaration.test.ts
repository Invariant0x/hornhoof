import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { repositoryFiles } from '../src/agent-fs.js';
import { readWarmServices, servicesNeeded, WARM_SERVICES, WarmServices, type WarmService } from '../src/warm-declaration.js';

/* #2091: which checks need a declared service is the repository's word: its programs, its test files and those it leaves out. */

const command = { program: 'svc', args: [], cwd: '.' };
const db: WarmService = {
  id: 'db', start: command, ready: command, piece: { create: command, drop: command, list: command, env: ['DB_URL'] },
  uses: { programs: ['vitest'], files: ['apps/server/test/**/*.test.ts'], without: ['apps/server/test/pure/**'] },
};
const declared = WarmServices.parse({ version: 1, services: [db] });
const repo = mkdtempSync(join(tmpdir(), 'hh-warm-declared-'));
const files = repositoryFiles(null);
afterAll(() => { files.stop(); rmSync(repo, { recursive: true, force: true }); });
for (const file of ['apps/server/test/a.test.ts', 'apps/server/test/pure/b.test.ts', 'apps/node/test/c.test.ts',
  'apps/server/test/postgres/p.pg.spec.ts', 'apps/server/vitest.postgres.config.ts', 'apps/server/src/x.ts', 'apps/web/test/w.test.tsx',
  'apps/server/drizzle/0000_init.sql']) {
  mkdirSync(join(repo, file, '..'), { recursive: true });
  writeFileSync(join(repo, file), '');
}
const vitest = (...args: string[]) => ['node', '/r/node_modules/vitest/vitest.mjs', 'run', ...args];
const ids = async (declaration: WarmServices, cwd: string, words: string[]) => (await servicesNeeded(files, declaration, repo, join(repo, cwd), words)).map(service => service.id);
const needs = (cwd: string, words: string[]) => ids(declared, cwd, words);

describe('the checks that need a declared service', () => {
  it.each([
    ['a test file of the service', 'apps/server', vitest('test/a.test.ts'), ['db']],
    ['the same file named from the repository', '', vitest('apps/server/test/a.test.ts'), ['db']],
    ['a file it leaves out', 'apps/server', vitest('test/pure/b.test.ts'), []],
    ['one it leaves out and one it needs', 'apps/server', vitest('test/pure/b.test.ts', 'test/a.test.ts'), ['db']],
    ['every test of its folder', 'apps/server', vitest(), ['db']],
    ['every test of the repository', '', vitest(), ['db']],
    ['a filter that names no file', 'apps/server', vitest('checkout'), ['db']],
    ['every test of a folder without its files', 'apps/node', vitest(), []],
    ['a file of another folder', 'apps/node', vitest('test/c.test.ts'), []],
    ['another program', 'apps/server', ['node', '/r/node_modules/typescript/bin/tsc', '-p', 'tsconfig.json'], []],
    ['a program it names, through npx', 'apps/server', ['npx', 'vitest', 'run', 'test/a.test.ts'], ['db']],
  ])('%s', async (_what, cwd, words, expected) => {
    expect(await needs(cwd, words)).toEqual(expected);
  });

  /* As a repository declares it: a database of some test files, and another of the rest. The words of a run say which of its
     test files it takes; a test's name, a line of a file or the value of another option never adds one (#2222). */
  const pg: WarmService = { ...db, id: 'pg', uses: { programs: ['vitest'], files: ['apps/server/test/postgres/**/*.pg.spec.ts'] } };
  const both = WarmServices.parse({ version: 1, services: [db, pg] });
  it.each([
    ['a file with a test name', 'apps/server', vitest('test/a.test.ts', '-t', 'keeps a plan'), ['db']],
    ['a test name before the file', 'apps/server', vitest('--testNamePattern', 'keeps', 'test/a.test.ts'), ['db']],
    ['a line of a file', 'apps/server', vitest('test/a.test.ts:12'), ['db']],
    ['a line of a file with a test name', 'apps/server', vitest('test/a.test.ts:12', '-t=keeps'), ['db']],
    ['a pg spec with a test name', 'apps/server', vitest('test/postgres/p.pg.spec.ts', '-t', 'keeps'), ['pg']],
    ['a line of a pg spec', 'apps/server', vitest('test/postgres/p.pg.spec.ts:7'), ['pg']],
    ['a test name alone, as with none', 'apps/server', vitest('-t', 'keeps'), ['db', 'pg']],
    ['a test name alone in a folder without their files', 'apps/web', vitest('-t', 'keeps'), []],
    ['a part of a file name', 'apps/server', vitest('a.te'), ['db']],
    ['a part of a file name, with a line', 'apps/server', vitest('p.pg:3'), ['pg']],
    ['a part of a file name of another folder', '', vitest('web/test'), []],
    ['a folder of pg specs', 'apps/server', vitest('test/postgres'), ['pg']],
    ['a config, which is no test file', 'apps/server', vitest('--config', 'vitest.postgres.config.ts'), ['db', 'pg']],
    ['a project named as a part of a file', 'apps/server', vitest('--project', 'a.test', 'test/postgres/p.pg.spec.ts'), ['pg']],
    ['a root named by an option', '', vitest('-r', 'apps/web'), []],
    ['a file below such a root', '', vitest('--root=apps/server', 'test/a.test.ts'), ['db']],
    ['the sources of a related run', 'apps/server', ['vitest', 'related', 'src/x.ts', '--run'], ['db', 'pg']],
    ['a time limit in its long spelling, beside a config of pg specs', 'apps/server', vitest('--config', 'vitest.postgres.config.ts', '--test-timeout', '0'), ['db', 'pg']],
    ['a test name in its long spelling', 'apps/server', vitest('test/a.test.ts', '--test-name-pattern', 'pg'), ['db']],
    ['a value of an option not known here, which may pick any file', 'apps/server', vitest('--config', 'vitest.postgres.config.ts', '--sequence.seed', 'a'), ['db', 'pg']],
    ['a file after an option known to take no value', 'apps/server', vitest('--silent', 'test/a.test.ts'), ['db']],
    ['a file after an option of no value by its no-', 'apps/server', vitest('--no-file-parallelism', 'test/a.test.ts'), ['db']],
  ])('%s', async (_what, cwd, words, expected) => {
    expect(await ids(both, cwd, words)).toEqual(expected);
  });

  /* #2242: what is behind a link is not listed, so a run that names one keeps its folder's services. */
  it('lists nothing behind a link a run names', async () => {
    const other = mkdtempSync(join(tmpdir(), 'hh-warm-declared-other-'));
    writeFileSync(join(other, 'q.pg.spec.ts'), '');
    symlinkSync(other, join(repo, 'apps/server/test/linked'));
    try {
      expect(await ids(both, 'apps/server', vitest('test/linked'))).toEqual(['db', 'pg']);
      expect(await ids(both, 'apps/server', vitest('test/a.test.ts', 'test/linked'))).toEqual(['db', 'pg']);
    } finally {
      rmSync(join(repo, 'apps/server/test/linked'));
      rmSync(other, { recursive: true, force: true });
    }
  });

  it('says why a declaration is not valid, and that one is gone since it was found', async () => {
    const at = mkdtempSync(join(tmpdir(), 'hh-warm-declared-read-'));
    mkdirSync(join(at, '.hornhoof'));
    writeFileSync(join(at, WARM_SERVICES), JSON.stringify({ version: 2, services: [] }));
    try {
      await expect(readWarmServices(files, at)).rejects.toThrow(/warm-services\.json is not valid: /);
      rmSync(join(at, WARM_SERVICES));
      await expect(readWarmServices(files, at)).rejects.toThrow(/warm-services\.json is gone/);
    } finally { rmSync(at, { recursive: true, force: true }); }
  });

  it('refuses a declaration with two services of one name or a variable not in capitals', () => {
    expect(WarmServices.safeParse({ version: 1, services: [db, db] }).success).toBe(false);
    expect(WarmServices.safeParse({ version: 1, services: [{ ...db, piece: { ...db.piece, env: ['db_url'] } }] }).success).toBe(false);
    expect(WarmServices.safeParse({ version: 1, services: [{ ...db, ready: undefined }] }).success).toBe(false);
    expect(WarmServices.safeParse({ version: 1, services: [{ ...db, start: undefined, ready: undefined }] }).success).toBe(true);
  });
});
