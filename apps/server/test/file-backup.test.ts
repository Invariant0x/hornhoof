import { randomBytes } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable } from 'node:stream';
import { eq, sql } from 'drizzle-orm';
import { describe, expect, it, onTestFinished } from 'vitest';
import { agents, attachments, departments, machineDepartments, machines } from '../src/db/schema.js';
import { backupView, takeBackupReport } from '../src/modules/files/backup.js';
import { fileStoreState } from '../src/modules/files/copies.js';
import { fileView, takeReport } from '../src/modules/files/network.js';
import { machineSeats } from '../src/modules/files/place.js';
import { dropDue, storeRound } from '../src/modules/files/sweep.js';
import { BACKUP_FILE_PATH, FILE_PATH, FileHolder, type FileLink } from '../src/modules/keeper/file-holder.js';
import { LeaderFiles } from '../src/modules/keeper/leader-files.js';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { hideSecretIn, storedTexts } from '../src/modules/tasks/hide-secret.js';
import { backupCompany, from, MACHINE_ID } from './helpers-backups.js';
import { as, invitePerson } from './helpers.js';

/* The store's own backup (#2056): every content a row names, kept apart from the live store, for 30 days after no row
   names it any more. Synthetic files and machines only; the rounds run at the times the test names. */

const DAY = 24 * 60 * 60 * 1000;
const rowsOf = <T>(answer: unknown): T[] => (answer as { rows: T[] }).rows;

async function stand() {
  const c = await backupCompany();
  const dir = mkdtempSync(join(tmpdir(), 'hornhoof-backup-'));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  c.app.ctx.config.filesDir = dir;
  const [server] = await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID));
  const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  /* A file a person sent: its bytes in the store, and its row. */
  const sent = async (bytes: Buffer, mediaType = 'application/octet-stream') => {
    const { sha256, size } = await c.app.ctx.files.putBytes(c.db, bytes);
    const [row] = await c.db.insert(attachments).values({ companyId: c.acme.id, agentId: orchestrator!.id, personId: c.owner.id, name: 'notes.bin', mediaType, sha256, size }).returning();
    return row!;
  };
  /* The CEO's restore, a dry run first: the answer names its digest, which the restore itself repeats. */
  const restore = (payload: object, who: object = as(c.ceo)) => c.app.inject({ method: 'POST', url: '/api/company/file-store/backup/restore', payload, ...who });
  // Sample a point between mutations even on the millisecond-resolution test database.
  const databaseTime = async () => {
    const read = async () => rowsOf<{ at: string }>(await c.db.execute(sql`SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS at`))[0]!.at;
    const at = await read();
    while (await read() <= at) await new Promise(resolve => setTimeout(resolve, 1));
    return at;
  };
  const rowOf = async (id: string) => (await c.db.select().from(attachments).where(eq(attachments.id, id)))[0];
  const round = (at: Date) => storeRound(c.app.ctx, at);
  const backedUp = (sha256: string) => existsSync(join(dir, 'store-backup', sha256.slice(0, 2), sha256));
  const live = (sha256: string) => c.app.ctx.files.store().has(sha256);
  const recorded = async (sha256: string) => rowsOf(await c.db.execute(sql`SELECT 1 FROM net.file_backups WHERE sha256 = ${sha256}`)).length === 1;
  const leader = new LeaderFiles(c.db, join(dir, 'store'), MACHINE_ID, () => c.app.ctx.files.key(c.db));
  /* A machine's keeper as it reaches the leader: its asks go to the leading app's routes under its id, and its streams to
     the leading keeper. Its backup lies beside its store. */
  const holderOn = (machine: string) => {
    const own = mkdtempSync(join(tmpdir(), 'hornhoof-holder-'));
    onTestFinished(() => rmSync(own, { recursive: true, force: true }));
    const link: FileLink = {
      leader: () => true,
      request: async (method, path, body) => {
        const res = await c.app.inject({ method, url: path, ...(body === undefined ? {} : { payload: body as object }), ...from(machine) });
        return { status: res.statusCode, body: res.json() };
      },
      stream: async (method, path, body) => {
        const backup = path.startsWith(BACKUP_FILE_PATH);
        const sha256 = path.slice((backup ? BACKUP_FILE_PATH : FILE_PATH).length);
        if (method === 'PUT') return { status: await leader.take(machine, sha256, body!, backup), length: null, body: Readable.from([]) };
        const found = await leader.give(machine, sha256, backup);
        return found.status === 200 ? { status: 200, length: found.length, body: found.stream() } : { status: found.status, length: null, body: Readable.from([]) };
      },
    };
    const holder = new FileHolder({ dir: join(own, 'store'), link, log: () => undefined });
    return { holder, backedUp: (sha256: string) => existsSync(join(own, 'store-backup', sha256.slice(0, 2), sha256)), backupDir: join(own, 'store-backup') };
  };
  const targetsOf = async (sha256: string) =>
    rowsOf<{ machine_id: string }>(await c.db.execute(sql`SELECT machine_id FROM net.file_targets WHERE sha256 = ${sha256}`)).map(row => row.machine_id).sort();
  return { ...c, dir, server: server!, orchestrator: orchestrator!, sent, restore, rowOf, databaseTime, round, backedUp, live, recorded, leader, holderOn, targetsOf };
}

describe("the store's own backup", () => {
  it('keeps every content a row names in a backup of its own on the leading machine, apart from its live store, and says so', async () => {
    const s = await stand();
    const t0 = new Date();
    const one = await s.sent(randomBytes(3000));
    const two = await s.sent(randomBytes(70_000));
    expect(s.backedUp(one.sha256!)).toBe(false);
    await s.round(t0);
    expect([s.backedUp(one.sha256!), s.backedUp(two.sha256!)]).toEqual([true, true]);
    /* A copy of its own: the live file can go and the backup keeps it. */
    await s.app.ctx.files.store().remove(one.sha256!);
    expect(s.backedUp(one.sha256!)).toBe(true);
    const sealed = rowsOf<{ bytes: string }>(await s.db.execute(sql`SELECT sum(sealed_size) AS bytes FROM net.files`))[0]!.bytes;
    expect((await fileStoreState(s.app.ctx)).backup).toEqual({
      machineId: s.server.id,
      apart: false,
      away: false,
      files: 2,
      bytes: Number(sealed),
      waiting: 0,
      keptAt: t0.toISOString(),
      oldestAt: new Date(rowsOf<{ since: string }>(await s.db.execute(sql`SELECT since FROM net.file_backup_names WHERE attachment_id = ${one.id}`))[0]!.since).toISOString(),
      keepDays: 30,
    });
  });

  it('keeps a deleted file 30 days after its row went, and lets it go after them', async () => {
    const s = await stand();
    const t0 = new Date();
    const row = await s.sent(randomBytes(5000));
    await s.round(t0);
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    const gone = new Date(t0.getTime() + 60_000);
    await s.round(gone);
    /* The live store lets it go a day after no row names it; the backup keeps it. */
    await s.round(new Date(gone.getTime() + 2 * DAY));
    expect([s.live(row.sha256!), s.backedUp(row.sha256!)]).toEqual([false, true]);
    await s.round(new Date(gone.getTime() + 30 * DAY - 60_000));
    expect([s.backedUp(row.sha256!), await s.recorded(row.sha256!)]).toEqual([true, true]);
    await s.round(new Date(gone.getTime() + 30 * DAY + 60_000));
    expect([s.backedUp(row.sha256!), await s.recorded(row.sha256!)]).toEqual([false, false]);
    expect(rowsOf(await s.db.execute(sql`SELECT 1 FROM net.file_backup_names WHERE attachment_id = ${row.id}`))).toEqual([]);
  });

  it('keeps what a row named before it was overwritten, with when it named it, for 30 days', async () => {
    const s = await stand();
    const t0 = new Date();
    const row = await s.sent(randomBytes(4000));
    await s.round(t0);
    const after = await s.app.ctx.files.putBytes(s.db, randomBytes(4100));
    await s.db.update(attachments).set({ sha256: after.sha256, size: after.size }).where(eq(attachments.id, row.id));
    const changed = new Date(t0.getTime() + 60_000);
    await s.round(changed);
    const names = rowsOf<{ sha256: string; since: Date | string; until: Date | string | null }>(
      await s.db.execute(sql`SELECT sha256, since, until FROM net.file_backup_names WHERE attachment_id = ${row.id} ORDER BY since`),
    ).map(name => ({ sha256: name.sha256, since: new Date(name.since).toISOString(), until: name.until === null ? null : new Date(name.until).toISOString() }));
    expect(names.map(name => name.sha256)).toEqual([row.sha256, after.sha256]);
    expect(names[0]!.until).toBe(names[1]!.since);
    expect(names[1]!.until).toBeNull();
    expect(Date.parse(names[0]!.since)).toBeGreaterThanOrEqual(t0.getTime());
    expect(Date.parse(names[1]!.since)).toBeLessThan(changed.getTime());
    await s.round(new Date(changed.getTime() + 29 * DAY));
    expect([s.live(row.sha256!), s.backedUp(row.sha256!), s.backedUp(after.sha256)]).toEqual([false, true, true]);
    await s.round(new Date(changed.getTime() + 31 * DAY));
    expect([s.backedUp(row.sha256!), s.backedUp(after.sha256)]).toEqual([false, true]);
  });

  it('never lets go of a content a row names, however long ago it came, and keeps the days the CEO set', async () => {
    const s = await stand();
    const t0 = new Date();
    const kept = await s.sent(randomBytes(3000));
    const other = await s.sent(randomBytes(3000));
    await s.round(t0);
    await s.db.execute(sql`INSERT INTO net.file_backup_settings (keep_days, set_by) VALUES (7, 'person:test') ON CONFLICT (one) DO UPDATE SET keep_days = 7`);
    await s.db.delete(attachments).where(eq(attachments.id, other.id));
    await s.round(new Date(t0.getTime() + 60_000));
    await s.round(new Date(t0.getTime() + 8 * DAY));
    expect([s.backedUp(kept.sha256!), s.backedUp(other.sha256!)]).toEqual([true, false]);
    await s.round(new Date(t0.getTime() + 400 * DAY));
    expect([s.backedUp(kept.sha256!), await s.recorded(kept.sha256!)]).toEqual([true, true]);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ files: 1, keepDays: 7 });
  });

  it('keeps the days the CEO, or the orchestrator for him, sets, and takes them from nobody else', async () => {
    const s = await stand();
    const set = (payload: object, who: object = as(s.ceo)) => s.app.inject({ method: 'PATCH', url: '/api/company/file-store', payload, ...who });
    const zed = await invitePerson(s.app, s.ceo, { name: 'Zed', email: 'zed@acme.com', access: { whole: true } });
    expect((await set({ backupKeepDays: 7 }, as(zed))).statusCode).toBe(403);
    const done = await set({ backupKeepDays: 7 });
    expect([done.statusCode, (done.json() as { backup: { keepDays: number } }).backup.keepDays]).toEqual([200, 7]);
    expect((await set({ backupKeepDays: 90, copies: 3 }, { headers: orchestratorHeaders(s.owner.id, s.orchestrator.id) })).json()).toMatchObject({ copies: 3, backup: { keepDays: 90 } });
    expect(rowsOf<{ set_by: string }>(await s.db.execute(sql`SELECT set_by FROM net.file_backup_settings`))[0]!.set_by).toBe(`orchestrator:${s.orchestrator.id}`);
    for (const wrong of [{}, { backupKeepDays: 0 }, { backupKeepDays: 3651 }, { backupKeepDays: 2.5 }, { backupKeepDays: '7' }])
      expect((await set(wrong)).statusCode, JSON.stringify(wrong)).toBe(400);
    expect((await fileStoreState(s.app.ctx)).backup.keepDays).toBe(90);
  });

  it('keeps what a merge refused still names, and every content while a database set aside may be merged back', async () => {
    const s = await stand();
    const t0 = new Date();
    const at = (days: number) => new Date(t0.getTime() + days * DAY);
    const held = await s.sent(randomBytes(2000));
    const aside = await s.sent(randomBytes(2000));
    await s.round(t0);
    const [merge] = rowsOf<{ id: string }>(await s.db.execute(sql`INSERT INTO net.merges (source, label, status) VALUES ('machine:another', 'a copy', 'merged') RETURNING id`));
    const [conflict] = rowsOf<{ id: string }>(
      await s.db.execute(sql`INSERT INTO net.merge_conflicts (merge, tbl, key, op, kind, topic, here, there, why)
        VALUES (${merge!.id}, 'attachments', '{"id": "00000000-0000-4000-8000-0000000000aa"}', 'insert', 'refused', 'work', NULL, ${JSON.stringify({ sha256: held.sha256 })}::jsonb, 'refused') RETURNING id`),
    );
    await s.db.delete(attachments).where(eq(attachments.id, held.id));
    await s.db.delete(attachments).where(eq(attachments.id, aside.id));
    await s.round(at(0.01));
    await s.db.execute(sql.raw('CREATE DATABASE hornhoof_before_backup_test'));
    onTestFinished(() => s.db.execute(sql.raw('DROP DATABASE IF EXISTS hornhoof_before_backup_test')).then(() => undefined));
    await s.round(at(31));
    expect([s.backedUp(held.sha256!), s.backedUp(aside.sha256!)]).toEqual([true, true]);
    await s.db.execute(sql.raw('DROP DATABASE hornhoof_before_backup_test'));
    await s.round(at(32));
    expect([s.backedUp(held.sha256!), s.backedUp(aside.sha256!)]).toEqual([true, false]);
    /* A side picked, nothing names it. */
    await s.db.execute(sql`UPDATE net.merge_conflicts SET picked = 'here' WHERE id = ${conflict!.id}`);
    await s.round(at(33));
    expect(s.backedUp(held.sha256!)).toBe(false);
  });
});

describe("the store's backup on another machine", () => {
  it('keeps the backup on a machine apart from the live copies when the store has more machines than copies, and says so', async () => {
    const s = await stand();
    const machinesNow = [await s.worker('one'), await s.worker('two')];
    await s.round(new Date());
    const picked = (await fileStoreState(s.app.ctx)).backup.machineId!;
    expect(machinesNow).toContain(picked);
    const other = machinesNow.find(id => id !== picked)!;
    const row = await s.sent(randomBytes(6000));
    /* Its live copies are on the other machines; the leading one keeps none of the backup. */
    expect(await s.targetsOf(row.sha256!)).toEqual([s.server.id, other].sort());
    await s.round(new Date());
    expect(s.backedUp(row.sha256!)).toBe(false);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: picked, apart: true, files: 0, waiting: 1 });
    /* The backup takes room on its machine, still to come and once there. */
    const sealed = Number(rowsOf<{ sealed_size: string }>(await s.db.execute(sql`SELECT sealed_size FROM net.file_backups WHERE sha256 = ${row.sha256}`))[0]!.sealed_size);
    const taken = async () => (await machineSeats(s.db, s.server.id)).filter(seat => seat.id === picked).map(seat => seat.area - seat.room);
    expect(await taken()).toEqual([sealed]);
    const there = s.holderOn(picked);
    await there.holder.lookOnce();
    expect([there.backedUp(row.sha256!), there.holder.store.has(row.sha256!)]).toEqual([true, false]);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: picked, apart: true, files: 1, waiting: 0 });
    expect(await taken()).toEqual([sealed]);
  });

  it('keeps the backup beside a live copy on the one other machine there is, and says it is not apart', async () => {
    const s = await stand();
    const one = await s.worker('one');
    await s.round(new Date());
    const row = await s.sent(randomBytes(6000));
    expect(await s.targetsOf(row.sha256!)).toEqual([s.server.id, one].sort());
    await s.round(new Date());
    const there = s.holderOn(one);
    await there.holder.lookOnce();
    expect([there.backedUp(row.sha256!), there.holder.store.has(row.sha256!)]).toEqual([true, true]);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: one, apart: false, files: 1, waiting: 0 });
  });

  it('lets the backup machine let go of a content no row named for the days kept, and of nothing a row names', async () => {
    const s = await stand();
    const one = await s.worker('one');
    const t0 = new Date();
    const at = (minutes: number) => new Date(t0.getTime() + minutes * 60_000);
    await s.round(t0);
    const [kept, gone] = [await s.sent(randomBytes(3000)), await s.sent(randomBytes(3000))];
    await s.round(at(1));
    const there = s.holderOn(one);
    await there.holder.lookOnce();
    expect([there.backedUp(kept.sha256!), there.backedUp(gone.sha256!)]).toEqual([true, true]);
    await s.db.execute(sql`INSERT INTO net.file_backup_settings (keep_days, set_by) VALUES (1, 'person:test') ON CONFLICT (one) DO UPDATE SET keep_days = 1`);
    await s.db.delete(attachments).where(eq(attachments.id, gone.id));
    await s.round(at(2));
    /* The machine keeps reporting: a day and more later, the content goes from its backup, and then its record. */
    await s.db.update(machines).set({ reportAt: at(2 + 24 * 60 + 2) }).where(eq(machines.id, one));
    await s.round(at(2 + 24 * 60 + 2));
    expect(await s.recorded(gone.sha256!)).toBe(true);
    await there.holder.lookOnce();
    expect([there.backedUp(kept.sha256!), there.backedUp(gone.sha256!), await s.recorded(gone.sha256!)]).toEqual([true, false, false]);
  });

  it('fetches again a backup file its machine lost, as its census shows', async () => {
    const s = await stand();
    const one = await s.worker('one');
    await s.round(new Date());
    const row = await s.sent(randomBytes(3000));
    await s.round(new Date());
    const there = s.holderOn(one);
    await there.holder.lookOnce();
    await rm(join(there.backupDir, row.sha256!.slice(0, 2), row.sha256!));
    await there.holder.censusBackup(30);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ files: 0, waiting: 1 });
    await there.holder.lookOnce();
    expect(there.backedUp(row.sha256!)).toBe(true);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ files: 1, waiting: 0 });
  });

  it('keeps the backup on its machine while it is away, and moves it, with what only that machine keeps, once that machine keeps no files', async () => {
    const s = await stand();
    const t0 = new Date();
    /* One machine: the leading one keeps the backup, of a file deleted since and gone from the live store. */
    const old = await s.sent(randomBytes(4000));
    await s.round(t0);
    await s.db.delete(attachments).where(eq(attachments.id, old.id));
    await s.round(new Date(t0.getTime() + 60_000));
    await s.app.ctx.files.store().remove(old.sha256!);
    expect(s.backedUp(old.sha256!)).toBe(true);
    /* A machine joins: the backup goes to it, the content only the leading backup keeps too, and the leading one lets its go. */
    const one = await s.worker('one');
    await s.round(new Date());
    const first = s.holderOn(one);
    await first.holder.lookOnce();
    expect(first.backedUp(old.sha256!)).toBe(true);
    await s.round(new Date());
    expect(s.backedUp(old.sha256!)).toBe(false);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: one, away: false, files: 1, waiting: 0 });
    /* Away for a day, it keeps the backup: what only it keeps is not left behind. */
    const two = await s.worker('two');
    await s.db.update(machines).set({ reportAt: new Date(Date.now() - 2 * 24 * 60 * 60 * 1000) }).where(eq(machines.id, one));
    await s.round(new Date());
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: one, away: true, files: 1 });
    /* Back, its owner gives the files no room on it: the other machine is picked, and fetches what only the first kept once
       the first gave it back; then the first lets its backup go. */
    await s.db.update(machines).set({ reportAt: new Date(), fileStoreLimitBytes: 0 }).where(eq(machines.id, one));
    await s.round(new Date());
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: two, files: 0, waiting: 1 });
    const second = s.holderOn(two);
    await second.holder.lookOnce();
    expect(second.backedUp(old.sha256!)).toBe(false);
    await first.holder.lookOnce();
    await second.holder.lookOnce();
    expect(second.backedUp(old.sha256!)).toBe(true);
    await first.holder.lookOnce();
    expect(first.backedUp(old.sha256!)).toBe(false);
    await s.round(new Date());
    expect(s.backedUp(old.sha256!)).toBe(false);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: two, files: 1, waiting: 0 });
    /* A machine that keeps nothing of the backup any more neither fetches a content of it nor gives one back. */
    expect((await s.leader.give(one, old.sha256!, true)).status).toBe(403);
    expect(await s.leader.take(one, old.sha256!, Readable.from([randomBytes(4100)]), true)).toBe(403);
  });

  it('moves the backup off a machine that comes to work for a department to one that works for none, which takes each content before the first lets it go', async () => {
    const s = await stand();
    await s.worker('one');
    await s.worker('two');
    await s.worker('three');
    await s.round(new Date());
    const first = (await fileStoreState(s.app.ctx)).backup.machineId!;
    const row = await s.sent(randomBytes(4000));
    await s.round(new Date());
    const before = s.holderOn(first);
    await before.holder.lookOnce();
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: first, apart: true, files: 1, waiting: 0 });
    const [sales] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales', roleCode: 'SAL' }).returning();
    const [seller] = await s.db.insert(agents).values({ companyId: s.acme.id, departmentId: sales!.id, kind: 'worker', name: 'Seller', model: 'claude-opus-5-5' }).returning();
    await s.db.insert(machineDepartments).values({ machineId: first, departmentId: sales!.id, companyId: s.acme.id });
    await s.round(new Date());
    const next = (await fileStoreState(s.app.ctx)).backup.machineId!;
    expect(next).not.toBe(first);
    /* Until the machine picked says it holds a content, the first keeps it, through any look of its own. */
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: next, files: 0, waiting: 1 });
    await before.holder.lookOnce();
    expect([before.backedUp(row.sha256!), (await backupView(s.db, first, s.server.id)).clear]).toEqual([true, false]);
    const after = s.holderOn(next);
    await after.holder.lookOnce();
    expect(after.backedUp(row.sha256!)).toBe(true);
    expect((await fileStoreState(s.app.ctx)).backup).toMatchObject({ machineId: next, files: 1, waiting: 0 });
    await before.holder.lookOnce();
    expect(before.backedUp(row.sha256!)).toBe(false);
    /* The department's files go to its machine now. */
    const kept = await s.app.ctx.files.putBytes(s.db, randomBytes(3000), { agentId: seller!.id });
    expect(await s.targetsOf(kept.sha256)).toContain(first);
  });

  it('keeps the backup on a machine that works for a department while no machine that works for none can take it', async () => {
    const s = await stand();
    await s.worker('one');
    await s.worker('two');
    await s.round(new Date());
    const picked = (await fileStoreState(s.app.ctx)).backup.machineId!;
    const [sales] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales', roleCode: 'SAL' }).returning();
    for (const machine of await s.db.select({ id: machines.id }).from(machines).where(eq(machines.role, 'worker'))) {
      await s.db.insert(machineDepartments).values({ machineId: machine.id, departmentId: sales!.id, companyId: s.acme.id });
    }
    await s.round(new Date());
    expect((await fileStoreState(s.app.ctx)).backup.machineId).toBe(picked);
  });
});

describe('a restore from the store\'s backup', () => {
  it('puts a deleted file back as it was, only with the digest of a dry run of the same restore', async () => {
    const s = await stand();
    const t0 = new Date();
    const bytes = randomBytes(5000);
    const row = await s.sent(bytes);
    await s.round(t0);
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.round(new Date(t0.getTime() + 60_000));
    await s.round(new Date(t0.getTime() + 2 * DAY));
    expect(s.live(row.sha256!)).toBe(false);
    /* No restore without a dry run's digest. */
    expect((await s.restore({ attachmentId: row.id, dryRun: false })).statusCode).toBe(400);
    const dry = await s.restore({ attachmentId: row.id, dryRun: true });
    expect(dry.statusCode).toBe(200);
    const plan = dry.json() as { digest: string; items: { attachmentId: string; action: string; sha256: string; ready: boolean }[] };
    expect(plan.items).toEqual([expect.objectContaining({ attachmentId: row.id, action: 'again', sha256: row.sha256, ready: true })]);
    expect(await s.rowOf(row.id)).toBeUndefined();
    expect((await s.restore({ attachmentId: row.id, dryRun: false, digest: 'f'.repeat(64) })).statusCode).toBe(409);
    const done = await s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest });
    expect([done.statusCode, (done.json() as { applied: number }).applied]).toEqual([200, 1]);
    expect(await s.rowOf(row.id)).toMatchObject({ id: row.id, sha256: row.sha256, name: 'notes.bin', size: row.size });
    expect((await s.app.ctx.files.bytes(s.db, row.sha256!)).equals(bytes)).toBe(true);
    /* Once back, the same restore has nothing more to do. */
    expect((await s.restore({ attachmentId: row.id, dryRun: true })).json()).toMatchObject({ items: [] });
  });

  it('puts back the bytes a row had at the moment the CEO names, before it was overwritten', async () => {
    const s = await stand();
    const t0 = new Date();
    const before = randomBytes(4000);
    const row = await s.sent(before);
    await s.round(t0);
    const at = await s.databaseTime();
    const after = await s.app.ctx.files.putBytes(s.db, randomBytes(4100));
    await s.db.update(attachments).set({ sha256: after.sha256, size: after.size }).where(eq(attachments.id, row.id));
    await s.round(new Date(t0.getTime() + 60_000));
    await s.round(new Date(t0.getTime() + 2 * DAY));
    const plan = (await s.restore({ attachmentId: row.id, at, dryRun: true })).json() as { digest: string; items: { action: string; sha256: string }[] };
    expect(plan.items).toEqual([expect.objectContaining({ action: 'back', sha256: row.sha256 })]);
    expect((await s.restore({ attachmentId: row.id, at, dryRun: false, digest: plan.digest })).statusCode).toBe(200);
    expect(await s.rowOf(row.id)).toMatchObject({ sha256: row.sha256, size: before.length });
    expect((await s.app.ctx.files.bytes(s.db, row.sha256!)).equals(before)).toBe(true);
  });

  it('puts the whole store back as it was at a moment, and leaves the files that came after as they are', async () => {
    const s = await stand();
    const t0 = new Date();
    const [one, two] = [await s.sent(randomBytes(3000)), await s.sent(randomBytes(3000))];
    await s.round(t0);
    const at = await s.databaseTime();
    await s.db.delete(attachments).where(eq(attachments.id, one.id));
    await s.db.delete(attachments).where(eq(attachments.id, two.id));
    const later = await s.sent(randomBytes(3000));
    const brief = await s.sent(randomBytes(3000));
    await s.round(new Date(t0.getTime() + 60_000));
    /* One that came after the moment and went again, and a name of another company's file: neither comes back. */
    await s.db.delete(attachments).where(eq(attachments.id, brief.id));
    await s.round(new Date(t0.getTime() + 90_000));
    const other = '00000000-0000-4000-8000-0000000000bb';
    await s.db.execute(sql`INSERT INTO net.file_backup_names (attachment_id, company_id, sha256, "row", since, until)
      VALUES (gen_random_uuid(), ${other}, ${one.sha256}, ${JSON.stringify({ company_id: other, name: 'theirs.bin' })}::jsonb, ${t0.toISOString()}::timestamptz, ${new Date(t0.getTime() + 40_000).toISOString()}::timestamptz)`);
    const plan = (await s.restore({ at, dryRun: true })).json() as { digest: string; items: { attachmentId: string; action: string }[] };
    expect(plan.items.map(item => [item.attachmentId, item.action]).sort()).toEqual([[one.id, 'again'], [two.id, 'again']].sort());
    expect((await s.restore({ at, dryRun: false, digest: plan.digest })).json()).toMatchObject({ applied: 2, waiting: 0 });
    expect([await s.rowOf(one.id), await s.rowOf(two.id), await s.rowOf(later.id), await s.rowOf(brief.id)].map(row => row?.id)).toEqual([one.id, two.id, later.id, undefined]);
    /* A whole store needs its moment. */
    expect((await s.restore({ dryRun: true })).statusCode).toBe(400);
  });

  it('takes a restore from the CEO or the orchestrator for him alone, and of his own company', async () => {
    const s = await stand();
    const row = await s.sent(randomBytes(3000));
    await s.round(new Date());
    const zed = await invitePerson(s.app, s.ceo, { name: 'Zed', email: 'zed@acme.com', access: { whole: true } });
    const [sales] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales', roleCode: 'SAL' }).returning();
    const [head] = await s.db.insert(agents).values({ companyId: s.acme.id, departmentId: sales!.id, kind: 'head', name: 'Sales head', model: 'claude-opus-5-5' }).returning();
    for (const [who, status] of [[as(zed), 403], [{ headers: orchestratorHeaders(s.owner.id, head!.id) }, 403], [{}, 401]] as const)
      expect((await s.restore({ attachmentId: row.id, dryRun: true }, who)).statusCode, JSON.stringify(who)).toBe(status);
    expect((await s.restore({ attachmentId: row.id, dryRun: true }, { headers: orchestratorHeaders(s.owner.id, s.orchestrator.id) })).statusCode).toBe(200);
    for (const wrong of [{ dryRun: 'yes' }, { attachmentId: 'x', dryRun: true }, { at: 'yesterday', dryRun: true }, { dryRun: true, more: 1 }])
      expect((await s.restore(wrong)).statusCode, JSON.stringify(wrong)).toBe(400);
  });

  it('says in its dry run which row cannot come back as what it names is gone, and leaves it out', async () => {
    const s = await stand();
    const t0 = new Date();
    const [helper] = await s.db.insert(agents).values({ companyId: s.acme.id, kind: 'worker', name: 'Helper', model: 'claude-opus-5-5' }).returning();
    const { sha256, size } = await s.app.ctx.files.putBytes(s.db, randomBytes(3000));
    const [row] = await s.db.insert(attachments).values({ companyId: s.acme.id, agentId: helper!.id, name: 'helper.bin', mediaType: 'application/octet-stream', sha256, size }).returning();
    await s.round(t0);
    await s.db.delete(attachments).where(eq(attachments.id, row!.id));
    await s.db.delete(agents).where(eq(agents.id, helper!.id));
    await s.round(new Date(t0.getTime() + 60_000));
    const plan = (await s.restore({ attachmentId: row!.id, dryRun: true })).json() as { digest: string; items: unknown[] };
    expect(plan.items).toEqual([expect.objectContaining({ action: 'again', ready: false, reason: 'agent gone' })]);
    expect((await s.restore({ attachmentId: row!.id, dryRun: false, digest: plan.digest })).json()).toMatchObject({ applied: 0, items: [expect.objectContaining({ status: 'gone' })] });
    expect(await s.rowOf(row!.id)).toBeUndefined();
  });

  it('puts nothing back from a backup copy changed on its disk', async () => {
    const s = await stand();
    const t0 = new Date();
    const row = await s.sent(randomBytes(5000));
    await s.round(t0);
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.round(new Date(t0.getTime() + 60_000));
    await s.round(new Date(t0.getTime() + 2 * DAY));
    const path = join(s.dir, 'store-backup', row.sha256!.slice(0, 2), row.sha256!);
    const copy = readFileSync(path);
    copy[copy.length - 5]! ^= 0xff;
    writeFileSync(path, copy);
    const plan = (await s.restore({ attachmentId: row.id, dryRun: true })).json() as { digest: string };
    const done = await s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest });
    expect(done.json()).toMatchObject({ applied: 0, items: [expect.objectContaining({ status: 'refused' })] });
    expect([await s.rowOf(row.id), s.live(row.sha256!)]).toEqual([undefined, false]);
  });

  it('asks the machine that keeps the backup for what is to come back, and puts it back once it came', async () => {
    const s = await stand();
    const one = await s.worker('one');
    const t0 = new Date();
    await s.round(t0);
    const bytes = randomBytes(6000);
    const row = await s.sent(bytes);
    await s.round(new Date());
    const there = s.holderOn(one);
    await there.holder.lookOnce();
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.round(new Date());
    /* No row named it for two days: the live store lets it go, here and on that machine. */
    await s.db.execute(sql`UPDATE net.files SET unused_since = now() - interval '2 days' WHERE sha256 = ${row.sha256}`);
    await s.round(new Date());
    await there.holder.lookOnce();
    expect([s.live(row.sha256!), there.holder.store.has(row.sha256!), there.backedUp(row.sha256!)]).toEqual([false, false, true]);
    const plan = (await s.restore({ attachmentId: row.id, dryRun: true })).json() as { digest: string };
    expect((await s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest })).json()).toMatchObject({ applied: 0, waiting: 1 });
    await there.holder.lookOnce();
    expect((await s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest })).json()).toMatchObject({ applied: 1, waiting: 0 });
    expect((await s.app.ctx.files.bytes(s.db, row.sha256!)).equals(bytes)).toBe(true);
    expect(there.backedUp(row.sha256!)).toBe(true);
  });

  it('lets go at once of a text a secret was hidden in, and of every row of it that named the secret, so no restore brings it back', async () => {
    const s = await stand();
    const t0 = new Date();
    const secret = 'sk-test-0000-backup-secret';
    const row = await s.sent(Buffer.from(`token ${secret} here`), 'text/plain');
    await s.round(t0);
    await s.db.transaction(tx => hideSecretIn(tx as unknown as typeof s.db, s.acme.id, s.owner.id, secret, storedTexts(s.app.ctx, tx)));
    const hidden = (await s.rowOf(row.id))!;
    expect(hidden.sha256).not.toBe(row.sha256);
    await s.round(new Date(t0.getTime() + 60_000));
    expect([s.backedUp(row.sha256!), await s.recorded(row.sha256!), s.backedUp(hidden.sha256!)]).toEqual([false, false, true]);
    const names = rowsOf<{ sha256: string; row: unknown }>(await s.db.execute(sql`SELECT sha256, "row" FROM net.file_backup_names WHERE attachment_id = ${row.id}`));
    expect(names.map(name => name.sha256)).toEqual([hidden.sha256]);
    expect(JSON.stringify(names)).not.toContain(secret);
    expect((await s.restore({ attachmentId: row.id, at: new Date(t0.getTime() + 1).toISOString(), dryRun: true })).json()).toMatchObject({ items: [] });
  });
});

describe('recovering files from verified copies', () => {
  it('restores readable bytes when a live record has lost its file', async () => {
    const s = await stand();
    const at = new Date();
    const bytes = Buffer.from('retained attachment');
    const row = await s.sent(bytes);
    const sha = row.sha256!;
    await s.round(at);
    expect(s.backedUp(sha)).toBe(true);
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.round(new Date(at.getTime() + 60_000));
    await s.app.ctx.files.store().remove(sha);
    const plan = (await s.restore({ attachmentId: row.id, dryRun: true })).json();
    const result = (await s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest })).json();
    expect(result.applied).toBe(1);
    expect(s.live(sha)).toBe(true);
    expect(await s.app.ctx.files.bytes(s.db, sha)).toEqual(bytes);
  });

  it.each(['unrecorded', 'missing', 'damaged'])('repairs a damaged live file from another live holder with a %s backup', async condition => {
    const s = await stand();
    const bytes = Buffer.from('another verified holder');
    const row = await s.sent(bytes);
    const sha = row.sha256!;
    await s.round(new Date());
    const remote = await s.worker('two');
    const path = s.app.ctx.files.store().path(sha);
    const good = readFileSync(path);
    await s.db.execute(sql`INSERT INTO net.file_copies (sha256, machine_id, verified) VALUES (${sha}, ${remote}, true) ON CONFLICT DO NOTHING`);
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.round(new Date());
    if (condition === 'unrecorded') await s.db.execute(sql`DELETE FROM net.file_backups WHERE sha256 = ${sha}`);
    else if (condition === 'missing') await s.app.ctx.files.backupStore().remove(sha);
    else writeFileSync(s.app.ctx.files.backupStore().path(sha), 'damaged backup');
    writeFileSync(path, 'damaged');
    const plan = (await s.restore({ attachmentId: row.id, dryRun: true })).json();
    const run = () => s.restore({ attachmentId: row.id, dryRun: false, digest: plan.digest });
    expect((await run()).json()).toMatchObject({ applied: 0, waiting: 1 });
    expect((await fileView(s.db, remote, new Date(), s.server.id)).want).toContain(sha);
    expect(await s.leader.take(remote, sha, Readable.from([good]))).toBe(201);
    expect((await run()).json()).toMatchObject({ applied: 1 });
    expect(await s.app.ctx.files.bytes(s.db, sha)).toEqual(bytes);
  });

  it('keeps live bytes already marked for removal while a retained version is waiting for its backup', async () => {
    const s = await stand();
    const row = await s.sent(Buffer.from('last readable copy'));
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.db.execute(sql`UPDATE net.files SET drop_at = now() WHERE sha256 = ${row.sha256}`);
    await dropDue(s.app.ctx, new Date(Date.now() + 60_000));
    expect(s.live(row.sha256!)).toBe(true);
    await s.round(new Date());
    expect(s.backedUp(row.sha256!)).toBe(true);
  });

  it('protects the last remote bytes until a retained file reaches backup', async () => {
    const s = await stand();
    const remote = await s.worker('one');
    const row = await s.sent(Buffer.from('remote history'));
    const sha = row.sha256!;
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.app.ctx.files.store().remove(sha);
    await s.db.execute(sql`DELETE FROM net.file_copies WHERE sha256 = ${sha}`);
    await s.db.execute(sql`INSERT INTO net.file_copies (sha256, machine_id, verified) VALUES (${sha}, ${remote}, true)`);
    await s.db.execute(sql`UPDATE net.files SET drop_at = now() WHERE sha256 = ${sha}`);
    expect.soft((await fileView(s.db, remote, new Date(Date.now() + 60_000), s.server.id)).drop).not.toContain(sha);
    await takeReport(s.db, remote, { held: [], dropped: [sha] });
    expect(rowsOf(await s.db.execute(sql`SELECT 1 FROM net.files WHERE sha256 = ${sha}`))).toHaveLength(1);
  });

  it('recalls a missing live file when a remote backup holder requests its first copy', async () => {
    const s = await stand();
    const remote = await s.worker('one');
    const row = await s.sent(Buffer.from('pending backup'));
    await s.round(new Date());
    await s.app.ctx.files.store().remove(row.sha256!);
    await s.db.execute(sql`UPDATE net.files SET wanted_at = NULL WHERE sha256 = ${row.sha256}`);
    expect((await s.leader.give(remote, row.sha256!, true)).status).toBe(404);
    expect(rowsOf(await s.db.execute(sql`SELECT 1 FROM net.files WHERE sha256 = ${row.sha256} AND wanted_at IS NOT NULL`))).toHaveLength(1);
  });

  it('retains an overwritten version that lived entirely between two sweeps', async () => {
    const s = await stand();
    const start = new Date();
    const row = await s.sent(Buffer.from('first'));
    await s.round(start);
    const middle = await s.app.ctx.files.putBytes(s.db, Buffer.from('second'));
    const last = await s.app.ctx.files.putBytes(s.db, Buffer.from('third'));
    for (const version of [middle, last]) {
      await s.db.update(attachments).set({ sha256: version.sha256, size: version.size }).where(eq(attachments.id, row.id));
    }
    await s.round(new Date(start.getTime() + 60_000));
    const versions = rowsOf<{sha256: string}>(await s.db.execute(sql`select sha256 from net.file_backup_names where attachment_id = ${row.id}`)).map(v => v.sha256);
    expect(versions).toContain(middle.sha256);
  });
});

describe('restore preview consistency', () => {
  it('keeps a newer edit made after the owner approved the preview', async () => {
    const s = await stand();
    const start = new Date();
    const original = await s.sent(Buffer.from('original'));
    await s.round(start);
    const at = await s.databaseTime();
    const previous = await s.app.ctx.files.putBytes(s.db, Buffer.from('previewed'));
    const latest = await s.app.ctx.files.putBytes(s.db, Buffer.from('new edit'));
    const set = (version: typeof latest) => s.db.update(attachments).set({ sha256: version.sha256, size: version.size }).where(eq(attachments.id, original.id));
    await set(previous);
    await s.round(new Date(start.getTime() + 60_000));
    const request = { attachmentId: original.id, at };
    const preview = (await s.restore({ ...request, dryRun: true })).json();
    expect(preview.items).toHaveLength(1);
    await set(latest);
    const result = await s.restore({ ...request, dryRun: false, digest: preview.digest });
    expect({ status: result.statusCode, keptLatest: (await s.rowOf(original.id))?.sha256 === latest.sha256 }).toEqual({ status: 409, keptLatest: true });
  });
});

describe('backup cleanup with a set-aside database', () => {
  it('preserves local and remote historical files missing from the restored catalog', async () => {
    const s = await stand();
    const row = await s.sent(Buffer.from('old historical file'));
    await s.round(new Date());
    expect(s.backedUp(row.sha256!)).toBe(true);
    const remote = await s.worker('one');
    const former = await s.worker('two');
    await s.db.execute(sql.raw('CREATE DATABASE hornhoof_before_restore_review'));
    onTestFinished(() => s.db.execute(sql.raw('DROP DATABASE IF EXISTS hornhoof_before_restore_review')).then(() => undefined));
    await s.db.delete(attachments).where(eq(attachments.id, row.id));
    await s.db.execute(sql`DELETE FROM net.file_backup_names WHERE sha256 = ${row.sha256}`);
    await s.db.execute(sql`DELETE FROM net.file_backups WHERE sha256 = ${row.sha256}`);
    await s.round(new Date());
    expect.soft(s.backedUp(row.sha256!)).toBe(true);
    expect.soft((await backupView(s.db, former, s.server.id)).clear).toBe(false);
    expect.soft(await takeBackupReport(s.db, remote, { held: [row.sha256!], dropped: [] })).toEqual([]);
  });
});
