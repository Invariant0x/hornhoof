import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, onTestFinished } from 'vitest';
import { migrateOrFollow, migrateWhenAlone, runMigrate } from '../src/migrate.js';

async function migrateWith(env: NodeJS.ProcessEnv) {
  const lines: string[] = [];
  const code = await runMigrate(env, line => lines.push(line));
  return { code, lines };
}

describe('the migrate entry point', () => {
  it('says what is missing without a database address', async () => {
    const { code, lines } = await migrateWith({});
    expect(code).toBe(1);
    expect(lines).toEqual(['DATABASE_URL is not set.']);
  });

  it('fails plainly when the database does not answer, and hides the password', async () => {
    const { code, lines } = await migrateWith({ DATABASE_URL: 'postgres://hornhoof:s3cret@127.0.0.1:1/hornhoof' });
    expect(code).toBe(1);
    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatch(/^Could not bring the database up to this build:/);
    expect(lines[0]).not.toContain('s3cret');
    expect(lines[0]).toContain('ECONNREFUSED');
  });

  it('gives the error code when the driver has no message, as with localhost on two addresses', async () => {
    const { code, lines } = await migrateWith({ DATABASE_URL: 'postgres://hornhoof@localhost:1/hornhoof' });
    expect(code).toBe(1);
    expect(lines[0]).toContain('ECONNREFUSED');
  });
});

describe('the migrate service on a machine that keeps a copy', () => {
  function control(): string {
    const dir = mkdtempSync(join(tmpdir(), 'hh-migrate-'));
    onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
    return dir;
  }

  it("leaves a copy's schema alone", async () => {
    const dir = control();
    const lines: string[] = [];
    let ran = 0;
    const run = async () => void (ran += 1);
    expect(await migrateOrFollow({ HORNHOOF_CONTROL_DIR: dir }, run, line => lines.push(line))).toBe('migrated');
    expect([ran, lines]).toEqual([1, []]);
    writeFileSync(join(dir, 'replica.json'), JSON.stringify({ since: new Date().toISOString() }));
    expect(await migrateOrFollow({ HORNHOOF_CONTROL_DIR: dir }, run, line => lines.push(line))).toBe('follows');
    expect([ran, lines]).toEqual([1, ['This machine keeps a copy; its schema comes from the company server.']]);
  });

  it('ends well without touching the database of a copy', async () => {
    const dir = control();
    writeFileSync(join(dir, 'replica.json'), '{}');
    /* An address nothing answers at: a migration tried there would fail. */
    const { code, lines } = await migrateWith({ DATABASE_URL: 'postgres://hornhoof:s3cret@127.0.0.1:1/hornhoof', HORNHOOF_CONTROL_DIR: dir });
    expect(code).toBe(0);
    expect(lines).toEqual(['This machine keeps a copy; its schema comes from the company server.']);
  });
});

describe('an app that starts with no keeper beside it', () => {
  it('brings the database up itself, and leaves that to the migrate service where a keeper runs', async () => {
    const asked: string[] = [];
    const migrate = async (url: string) => asked.push(url);
    await migrateWhenAlone({ keeper: true }, 'postgres://db/kept', migrate);
    expect(asked).toEqual([]);
    await migrateWhenAlone({ keeper: false }, 'postgres://db/alone', migrate);
    expect(asked).toEqual(['postgres://db/alone']);
  });
});

describe("the migrate service asked for a hand-over's working copy", () => {
  /* A build's migrations folder with one migration for each of these times, as drizzle-kit writes one. */
  function build(times: number[]): string {
    const dir = mkdtempSync(join(tmpdir(), 'hh-migrate-build-'));
    onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
    mkdirSync(join(dir, 'meta'));
    const entries = times.map((when, idx) => ({ idx, version: '7', when, tag: `000${idx}_m`, breakpoints: true }));
    writeFileSync(join(dir, 'meta', '_journal.json'), JSON.stringify({ version: '7', dialect: 'postgresql', entries }));
    for (const entry of entries) writeFileSync(join(dir, `${entry.tag}.sql`), 'SELECT 1;');
    return dir;
  }

  /* A machine that keeps a copy asks it, with the count of the leader's migrations, of a working copy that has these and
     ends at that count once migrated. */
  async function handOver(want: string, times: number[], applied: number[], after = Number(want)) {
    const dir = mkdtempSync(join(tmpdir(), 'hh-migrate-'));
    onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
    writeFileSync(join(dir, 'replica.json'), '{}');
    const opened: string[] = [];
    let migrated = 0;
    const open = (url: string) => {
      opened.push(url);
      return { applied: async () => applied, migrate: async () => { migrated += 1; return after; } };
    };
    const lines: string[] = [];
    const env = { DATABASE_URL: 'postgres://hornhoof:s3cret@db:5432/hornhoof', HORNHOOF_CONTROL_DIR: dir, HORNHOOF_UPLOAD_MIGRATIONS: want };
    const code = await runMigrate(env, line => lines.push(line), open, build(times));
    return { code, lines, migrated, opened };
  }

  it('brings the working copy alone to the leader\'s schema, though the machine keeps a copy', async () => {
    expect(await handOver('3', [10, 20, 30], [10, 20])).toEqual({
      code: 0, migrated: 1, lines: ["The working copy is at the company server's schema: 3 migrations."], opened: ['postgres://hornhoof:s3cret@db:5432/hornhoof_handover'],
    });
  });

  it('writes nothing, and says it waits for its update, while the build or the history is not the leader\'s', async () => {
    expect(await handOver('3', [10, 20], [10])).toMatchObject({
      code: 3, migrated: 0, lines: ["This build has 2 migrations and the company server's schema 3: this machine waits for its update to the company server's build before it gives what it holds."],
    });
    expect(await handOver('3', [10, 20, 30], [10, 25])).toMatchObject({
      code: 3, migrated: 0, lines: ["This machine's database has migrations this build does not have: it waits for an update that has them before it gives what it holds."],
    });
    expect(await handOver('3', [10, 20, 30], [10], 2)).toMatchObject({ code: 3, migrated: 1, lines: ["This build's migrations brought the working copy to 2 migrations, not the company server's 3."] });
  });

  it('runs nothing for a count that is no number', async () => {
    for (const want of ['', 'x', '0', '1;DROP']) {
      expect(await handOver(want, [10], []), want).toMatchObject({ code: 1, migrated: 0, lines: ["The count of the company server's migrations is no number."] });
    }
  });
});
