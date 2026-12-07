import { randomUUID } from 'node:crypto';
import type { Ctx } from '../../app.js';
import { GateBusy } from '../../db/gate.js';
import { loggable } from '../../errors.js';
import { readRestoreStatus } from '../backups/restore.js';
import { findThisMachine } from '../network/store.js';
import { ANOTHER_COMPANY, MergeRefused, runMerge } from './apply.js';
import { DIFFERENT } from './facts.js';
import { readKeeperState } from '../keeper/state.js';
import { replicaPassword } from '../keeper/replica.js';
import { complete, fastWay } from './check.js';
import { dropChoice, readChoice, type KeptDatabases } from './kept.js';
import { queryOf } from './leader.js';
import { pendingChanged } from '../nodes/parked.js';
import { KEPT_NAME, MACHINE_SOURCE, MACHINE_SOURCE_SQL, peerSource, setAside, UPLOAD_NAME, type MergeSource } from './source.js';
import { taskFor } from './task.js';
import { atThisVersion, postgresWorkbenches, type Workbenches } from './upgrade.js';
import { timeWords } from './words.js';

/* How often the merges are looked at while the app leads, and the longest a failed one waits for its next try. */
export const MERGE_EVERY_MS = 60_000;
export const RETRY_MAX_MS = 3_600_000;
const KEPT = 'kept:';
const UPLOAD = 'upload:';
/* The database a merge of the leader's own Postgres reads, by its source; null for any other source. */
const databaseOf = (source: string): string | null => {
  const name = source.startsWith(KEPT) ? source.slice(KEPT.length) : source.startsWith(UPLOAD) ? source.slice(UPLOAD.length) : '';
  return (source.startsWith(KEPT) ? KEPT_NAME : UPLOAD_NAME).test(name) ? name : null;
};
/* The moment an upload's name carries, YYYYMMDDtHHMMSS in UTC. */
const stampTime = (stamp: string): Date => new Date(`${stamp.slice(0, 4)}-${stamp.slice(4, 6)}-${stamp.slice(6, 8)}T${stamp.slice(9, 11)}:${stamp.slice(11, 13)}:${stamp.slice(13, 15)}Z`);
const GONE = 'The database is not on this server any more, so nothing of it was brought back.';
const LEFT_OUT = (at: string): string => `Left out with the database from before the restore of ${at}.`;

/* How the old database of a copy on another machine is opened: through the door the keeper holds to it, by its port. */
type PeerDatabases = { open(port: number, label: string): Promise<MergeSource> };

/* The database set aside before a merge, or made of an upload, that is not saved as a bundle yet, for the data keeper
   to dump and seal: the oldest first. The bundle is asked for at once and the merge does not wait for it, as the
   database stays until both are done. */
export async function forkWanted(db: Ctx['db']): Promise<{ id: string; database: string } | null> {
  const rows = await queryOf(db)<{ fork: string; source: string }>(
    `SELECT m.fork, m.source FROM net.merges m WHERE m.status IN ('pending', 'applied', 'merged', 'removing') AND m.fork IS NOT NULL AND (m.source LIKE 'kept:%' OR m.source LIKE 'upload:%')
       AND NOT EXISTS (SELECT 1 FROM net.backups b WHERE b.id = m.fork) ORDER BY m.created_at, m.source`,
  );
  const row = rows.find(found => databaseOf(found.source));
  return row ? { id: row.fork, database: databaseOf(row.source)! } : null;
}

type MergeRow = { id: string; source: string; label: string; status: 'pending' | 'applied' | 'merged' | 'removing' | 'done'; fork: string | null; tries: number; tried_at: string | Date | null; machine: string | null; created_at: string | Date };
type CopyMachine = { id: string; hostname: string; network_id: string | null; revoked_at: unknown; copy_old: number | null; role: string | null };

/* A machine that still holds data for the company: one gone from it, or that stopped holding data, never shows its old
   copy again. */
const holdsData = (machine: CopyMachine | undefined): boolean => !!machine && !machine.revoked_at && machine.role === 'data';
const LEFT = (machine: CopyMachine | undefined): string => `${machine?.hostname || 'The machine'} left before its old copy was read.`;

/* What the merge of an old database of the machine this app runs on shows: done, with the proof, or why it waits. */
type Verdict = { done: string } | { waits: string };
const PERSON = 'the merge waits for a person to decide.';

/* The merge that brings back the database a restore set aside, as it stands: done when it brought it back, waited for
   while it may still, and for a person when it brought nothing of it back. Nothing shows while there is no such merge. */
function keptVerdict(set: string, kept: { label: string; status: MergeRow['status']; merged: boolean } | undefined): Verdict | null {
  if (!kept) return null;
  if (kept.merged) return { done: `${set}, and its own merge "${kept.label}" brought it back.` };
  if (kept.status === 'pending' || kept.status === 'applied') return { waits: `${set}, and its own merge "${kept.label}" has not brought it back yet: this merge waits for it.` };
  return { waits: `${set}, and its own merge "${kept.label}" brought nothing of it back: ${PERSON}` };
}

/* Runs the merges of the databases that came back, one at a time, while the app leads: it finds the databases restores
   set aside, applies each merge and then checks it, and drops a database once it is merged or left out and saved as a
   bundle. A merge that fails is tried again, each time after twice as long. */
export class Merger {
  private timer: NodeJS.Timeout | undefined;
  private running: Promise<void> | null = null;

  constructor(
    private readonly ctx: Ctx,
    private readonly kept: KeptDatabases,
    private readonly opts: { everyMs?: number; now?: () => Date; peers?: PeerDatabases; workbenches?: Workbenches } = {},
  ) {}

  /* A copy's old database is read as the role that only reads, whose password every data machine can tell. */
  private peers(): PeerDatabases {
    return this.opts.peers ?? { open: (port, label) => peerSource(port, replicaPassword(this.ctx.config.secret), label) };
  }

  private workbenches(): Workbenches {
    return this.opts.workbenches ?? postgresWorkbenches(this.ctx.db, this.ctx.config);
  }

  /* Working copies an app that stopped in the middle of a merge left: none is in use between two looks. */
  private async sweep(): Promise<void> {
    try {
      await this.workbenches().sweep();
    } catch (err) {
      this.ctx.log.warn({ error: loggable(err) }, 'Could not remove a working copy a merge left. Trying again in a minute.');
    }
  }

  /* The network ids of the machines whose old copy a merge still has to read: the keeper opens a door to each. */
  async doors(): Promise<string[]> {
    /* None to the machine this app runs on: no door leads from a machine to itself. */
    const rows = await queryOf(this.ctx.db)<{ id: string }>(
      `SELECT DISTINCT m.network_id AS id FROM net.merges g JOIN public.machines m ON m.id = g.machine
        WHERE g.source LIKE 'machine:%' AND g.status IN ('pending', 'applied') AND m.revoked_at IS NULL AND m.role = 'data' AND m.network_id IS NOT NULL
          AND m.network_id IS DISTINCT FROM $1 ORDER BY 1`,
      [this.ctx.config.machineId],
    );
    return rows.map(row => row.id);
  }

  start(): void {
    this.stop();
    this.timer = setInterval(() => void this.tick(), this.opts.everyMs ?? MERGE_EVERY_MS);
    this.timer.unref();
  }

  stop(): void {
    clearInterval(this.timer);
    this.timer = undefined;
  }

  private now(): Date {
    return this.opts.now?.() ?? new Date();
  }

  /* Whether a merge waits to be applied or checked, so that no update goes on meanwhile: migrations could part the
     shapes of the two databases. One that can never run, as its database is of another shape or another company
     already, holds no update: it waits for the CEO to leave it out. */
  async pending(): Promise<boolean> {
    /* The old database of a copy on another machine holds no update up: it is read by its ids whatever the two
       schemas are, and its machine may be away for long. */
    const [row] = await queryOf(this.ctx.db)(
      "SELECT 1 AS found FROM net.merges WHERE status IN ('pending', 'applied') AND source NOT LIKE 'machine:%' AND error IS DISTINCT FROM $1 AND error IS DISTINCT FROM $2 LIMIT 1",
      [DIFFERENT, ANOTHER_COMPANY],
    );
    return Boolean(row);
  }

  /* Before the kept merge commits, a restored queue may still contain messages already delivered on the old database. */
  async holdsTelegram(): Promise<boolean> {
    if (!this.ctx.restores.ready() || readRestoreStatus(this.ctx.config.controlDir)?.state === 'running') return true;
    const [row] = await queryOf(this.ctx.db)(
      `SELECT 1 FROM net.merges WHERE source LIKE 'kept:%' AND status = 'pending'
       UNION ALL
       SELECT 1 FROM (SELECT kept FROM net.restores ORDER BY at DESC LIMIT 1) r
       WHERE r.kept IS NOT NULL AND NOT EXISTS (SELECT 1 FROM net.merges WHERE source = 'kept:' || r.kept)
       LIMIT 1`,
    );
    return Boolean(row);
  }

  /* A row for every database a restore set aside that has none yet. While a restore still runs nothing is told of the
     database it keeps: the updater says which one that is, and from when the restored one is, only when it is done. */
  async discover(): Promise<void> {
    const { db, config } = this.ctx;
    const q = queryOf(db);
    const status = readRestoreStatus(config.controlDir);
    if (status?.state === 'running') return;
    if (status?.state === 'done' && status.kept && status.dumpedAt) {
      await q(
        `INSERT INTO net.restores (attempt, backup, dumped_at, kept) VALUES ($1::uuid, $2::uuid, $3::timestamptz, $4)
         ON CONFLICT (attempt) DO UPDATE SET kept = EXCLUDED.kept WHERE net.restores.kept IS NULL`,
        [status.attempt, status.id, status.dumpedAt, status.kept],
      );
    }
    const known = new Set((await q<{ source: string }>('SELECT source FROM net.merges')).map(row => row.source));
    const there = await this.kept.list();
    /* A merge whose database is gone has nothing to bring back or to save, as when a backup restored later brings the
       record of a merge that still waited when it was made. */
    const waiting = await q<{ id: string; source: string; status: string; machine: string | null }>(
      "SELECT id, source, status, machine FROM net.merges WHERE status IN ('pending', 'applied', 'merged', 'removing') AND (source LIKE 'kept:%' OR source LIKE 'upload:%')",
    );
    for (const row of waiting.filter(found => !there.includes(found.source.slice(found.source.indexOf(':') + 1)))) await this.gone(row);
    for (const name of there) {
      /* Only ever a database a restore kept, or one made of an upload, whatever the list says. */
      if (!setAside(name) || known.has(`${KEPT_NAME.test(name) ? KEPT : UPLOAD}${name}`)) continue;
      try {
        if (KEPT_NAME.test(name)) await this.found(name);
        else await this.uploaded(name);
      } catch (err) {
        this.ctx.log.warn({ error: loggable(err) }, 'Could not look at a database a restore kept or a machine uploaded. Its merge waits.');
      }
    }
    await this.copies();
  }

  /* A merge whose database went. What a machine uploaded and the leader had not read yet is asked of it again; one that
     was read is as good as saved, and its machine may wipe. */
  private async gone(row: { id: string; source: string; status: string; machine: string | null }): Promise<void> {
    await this.ctx.db.transaction(async tx => {
      const q = queryOf(tx);
      await q("UPDATE net.merges SET status = 'done', done_at = now(), error = $2 WHERE id = $1::uuid", [row.id, GONE]);
      if (!row.source.startsWith(UPLOAD) || !row.machine) return;
      await q("UPDATE public.machines SET upload_state = $2 WHERE id = $1::uuid AND upload_state = 'received'", [row.machine, row.status === 'pending' || row.status === 'applied' ? 'waiting' : 'kept']);
    });
  }

  /* What a machine held when it stopped holding the data, loaded as a database of its own: its merge, with a bundle
     asked for as of a database a restore kept, and its machine told that the leader has it. */
  private async uploaded(name: string): Promise<void> {
    const [, prefix, stamp] = UPLOAD_NAME.exec(name)!;
    await this.ctx.db.transaction(async tx => {
      const q = queryOf(tx);
      const [machine] = await q<{ id: string; hostname: string }>('SELECT id, hostname FROM public.machines WHERE left(lower(network_id), 16) = $1 ORDER BY revoked_at NULLS FIRST, created_at DESC LIMIT 1', [prefix]);
      const label = `${machine?.hostname ? `${machine.hostname}'s copy` : 'A copy'}, uploaded ${timeWords(stampTime(stamp!), this.now())}`;
      await q('INSERT INTO net.merges (source, label, status, fork, machine) VALUES ($1, $2, $3, $4::uuid, $5::uuid) ON CONFLICT (source) DO NOTHING', [`${UPLOAD}${name}`, label, 'pending', randomUUID(), machine?.id ?? null]);
      if (machine) await q("UPDATE public.machines SET upload_state = 'received' WHERE id = $1::uuid AND upload_state = 'waiting'", [machine.id]);
    });
  }

  /* A copy that was made again says which attempt's old database waits on its machine, and under which term that
     database led, when it did: a merge for each that has none yet. One that was merged is done once its machine named
     another, or none, or left: the machine itself drops the database, and the leader drops nothing. Only a machine
     that holds the data is asked: no door leads to the database of one that stopped holding it. Nor is the machine this
     app runs on: a copy that took the server leads on the database its row still names as old (keeper/copy.ts keeps
     that one under the name the takeover promotes), or a restore set it aside with a merge of its own. */
  private async copies(): Promise<void> {
    const q = queryOf(this.ctx.db);
    await q(
      `INSERT INTO net.merges (source, label, status, machine)
       SELECT ${MACHINE_SOURCE_SQL}, m.hostname || CASE WHEN m.copy_old_led IS NULL THEN '''s copy from before it was made again' ELSE '''s database from when it led' END, 'pending', m.id
         FROM public.machines m
        WHERE m.revoked_at IS NULL AND m.copy_old IS NOT NULL AND m.role = 'data' AND m.network_id IS DISTINCT FROM $1
       ON CONFLICT (source) DO NOTHING`,
      [this.ctx.config.machineId],
    );
    await q(
      `UPDATE net.merges g SET status = 'done', done_at = now() WHERE g.source LIKE 'machine:%' AND g.status = 'merged'
         AND NOT EXISTS (SELECT 1 FROM public.machines m WHERE m.id = g.machine AND m.revoked_at IS NULL AND g.source = ${MACHINE_SOURCE_SQL})`,
    );
  }

  private async found(name: string): Promise<void> {
    const q = queryOf(this.ctx.db);
    const [restore] = await q<{ attempt: string; at: string | Date }>('SELECT attempt, dumped_at AS at FROM net.restores WHERE kept = $1 ORDER BY at DESC LIMIT 1', [name]);
    const label = restore ? `the database from before the restore of ${timeWords(new Date(restore.at), this.now())}` : `the database kept as ${name}`;
    const source = await this.kept.open(name, label);
    let holds: boolean;
    try {
      holds = (await source.query('SELECT 1 AS found FROM public.companies LIMIT 1')).length > 0;
    } finally {
      await source.close();
    }
    const choice = readChoice(this.ctx.config.controlDir);
    const chosen = Boolean(restore && choice?.attempt === restore.attempt);
    /* A database with no company in it holds nothing to bring back or to save. */
    const status = !holds || (chosen && !choice!.bringBack) ? 'removing' : 'pending';
    await q('INSERT INTO net.merges (source, label, status, fork) VALUES ($1, $2, $3, $4::uuid) ON CONFLICT (source) DO NOTHING', [`${KEPT}${name}`, label, status, holds ? randomUUID() : null]);
    /* The choice goes only now that the row that holds it is written. */
    if (chosen) dropChoice(this.ctx.config.controlDir);
  }

  /* One look at the merges: none while another runs, or while the app does not lead. */
  tick(): Promise<void> {
    this.running ??= this.look().finally(() => {
      this.running = null;
    });
    return this.running;
  }

  private async look(): Promise<void> {
    if (this.ctx.mode.current() !== 'lead') return;
    try {
      await this.discover();
      await this.drops();
      await this.sweep();
      await this.next();
      await this.tasks();
    } catch (err) {
      this.ctx.log.warn({ error: loggable(err) }, 'Could not look at the merges. Trying again in a minute.');
    }
    await this.ctx.telegram.resume();
    await this.parked();
  }

  /* What nodes said of jobs whose rows a merge has brought since is applied now: at each look, so also right after a
     merge ended and at the first look of a machine that just took the server. */
  private async parked(): Promise<void> {
    try {
      pendingChanged(this.ctx.db);
      await this.ctx.applyParked();
    } catch (err) {
      this.ctx.log.warn({ error: loggable(err) }, 'Could not apply what nodes said of jobs while their database was away. Trying again in a minute.');
    }
  }

  private async open(row: MergeRow, port?: number): Promise<MergeSource> {
    if (MACHINE_SOURCE.test(row.source)) {
      if (port === undefined) throw new MergeRefused("The keeper holds no door to that machine's database now.");
      return this.peers().open(port, row.label);
    }
    const name = databaseOf(row.source);
    if (!name) throw new MergeRefused('This Hornhoof cannot read this source yet.');
    return this.kept.open(name, row.label);
  }

  /* The source a merge writes from and checks against: an old database of a machine that is of an older version than
     this server's is read from a working copy brought to this one. upgraded: whether it is. */
  private async readable(row: MergeRow, port?: number): Promise<{ source: MergeSource; upgraded: boolean }> {
    const source = await this.open(row, port);
    if (!MACHINE_SOURCE.test(row.source)) return { source, upgraded: false };
    return atThisVersion(this.ctx, row.id, source, this.workbenches());
  }

  /* The machine a merge of a copy's old database reads, and the port of the keeper's door to it; no port while the
     keeper holds none. */
  private async machineOf(row: MergeRow): Promise<{ machine: CopyMachine | undefined; port: number | undefined }> {
    const [machine] = await queryOf(this.ctx.db)<CopyMachine>('SELECT id, hostname, network_id, revoked_at, copy_old, role FROM public.machines WHERE id = $1::uuid', [row.machine]);
    const doors = readKeeperState(this.ctx.config.controlDir)?.doors ?? {};
    return { machine, port: machine?.network_id ? doors[machine.network_id] : undefined };
  }

  /* The oldest merge that waits and is due: applied when it is pending, then checked. A copy's old database waits for
     its door without a try being counted, and ends unread when its machine left the company or stopped holding its
     data. One on the machine this app runs on is read through no door: see ownOld. */
  private async next(): Promise<void> {
    const q = queryOf(this.ctx.db);
    const waiting = await q<MergeRow>("SELECT id, source, label, status, fork, tries, tried_at, machine, created_at FROM net.merges WHERE status IN ('pending', 'applied') ORDER BY created_at, source");
    const own = (await findThisMachine(this.ctx.db, this.ctx.config))?.id;
    const now = this.now();
    const due = waiting.filter(found => !found.tried_at || now.getTime() - new Date(found.tried_at).getTime() >= Math.min(MERGE_EVERY_MS * 2 ** Math.min(found.tries - 1, 20), RETRY_MAX_MS));
    const picked = await this.pick(due, own);
    if (!picked) return;
    const { row, port } = picked;
    await q('UPDATE net.merges SET tried_at = $2::timestamptz, tries = tries + 1 WHERE id = $1::uuid', [row.id, now]);
    try {
      /* What a machine uploaded is a copy as much as one read on its machine. */
      /* A database that led wrote, so it is never taken by its ids alone. Nor is one whose merge was applied: what the
         merge recorded of its journal says nothing of its rows, so it is checked again on every try. */
      const led = MACHINE_SOURCE.exec(row.source)?.[2] !== undefined;
      if (row.status === 'pending' && !led && (port !== undefined || row.source.startsWith(UPLOAD)) && (await this.byIds(row, port))) return;
      if (row.status === 'pending') await this.apply(row, port);
      await this.check(row, port);
    } catch (err) {
      const said = err instanceof Error ? err.message : String(err);
      const error = err instanceof MergeRefused || err instanceof GateBusy ? said : `The merge stopped: ${said}`;
      await q('UPDATE net.merges SET error = $2 WHERE id = $1::uuid', [row.id, error]);
      /* The message is Hornhoof's own or the database's, and names no value of a row. */
      this.ctx.log.warn({ merge: row.id }, `A merge did not go through: ${err instanceof MergeRefused || err instanceof GateBusy ? said : 'it stopped'}. It is tried again later.`);
    }
  }

  /* The first of the merges due that can be tried now, with the keeper's door it goes through. On the way, one of an
     old database of the machine this app runs on is looked at, and one whose machine left ends unread. */
  private async pick(due: MergeRow[], own: string | undefined): Promise<{ row: MergeRow; port?: number } | undefined> {
    for (const found of due) {
      if (!MACHINE_SOURCE.test(found.source)) return { row: found };
      if (own && found.machine === own) {
        /* One that cannot be looked at now leaves the merges after it to go on. */
        await this.ownOld(found).catch((err: unknown) => this.ctx.log.warn({ merge: found.id, error: loggable(err) }, 'Could not look at a merge of an old database of the machine this app runs on. It waits.'));
        continue;
      }
      const at = await this.machineOf(found);
      if (!holdsData(at.machine)) {
        await queryOf(this.ctx.db)("UPDATE net.merges SET status = 'done', done_at = now(), error = $2 WHERE id = $1::uuid", [found.id, LEFT(at.machine)]);
        continue;
      }
      if (at.port !== undefined) return { row: found, port: at.port };
    }
    return undefined;
  }

  /* The merge of an old database of the machine this app runs on. Only a takeover the CEO chose promotes a database
     that led: a planned switch takes a copy whose subscription follows the leader, and another takeover one that proves
     it replicated past the old leader's end (keeper/taking.ts), which a database that led never does. So when the first
     time the machine took the server since the merge began was one the CEO chose, with no restore in between, its copy
     still kept that database under the name a takeover promotes (keeper/copy.ts swaps it out only once this merge
     ended): the machine leads on it, unless a restore since set it aside. The merge is done when that shows: no restore
     since, or the first restore since set it aside and its own merge of it brought it back (merged_at). One that only
     waits to bring it back is waited for; anything else, as one that left this server unread or was left out, or a
     machine that took the server otherwise, waits for a person, and says why. Nothing is dropped either way. */
  private async ownOld(row: MergeRow): Promise<void> {
    const q = queryOf(this.ctx.db);
    const verdict = await this.ownVerdict(row);
    if ('done' in verdict) {
      await q("UPDATE net.merges SET status = 'done', done_at = now(), error = $2 WHERE id = $1::uuid", [row.id, verdict.done]);
      this.ctx.log.info({ merge: row.id }, `A merge of an old database of the machine this app runs on is done: ${verdict.done}`);
      return;
    }
    await q('UPDATE net.merges SET error = $2 WHERE id = $1::uuid AND error IS DISTINCT FROM $2', [row.id, verdict.waits]);
  }

  /* What shows of the merge of an old database of the machine this app runs on, read and changing nothing. */
  private async ownVerdict(row: MergeRow): Promise<Verdict> {
    const q = queryOf(this.ctx.db);
    const now = this.now();
    const [took] = await q<{ at: string | Date; kind: string }>('SELECT at, kind FROM net.handovers WHERE to_machine_id = $1::uuid AND at >= $2::timestamptz ORDER BY at LIMIT 1', [row.machine, row.created_at]);
    const [named] = await q<{ hostname: string | null }>('SELECT hostname FROM public.machines WHERE id = $1::uuid', [row.machine]);
    const name = named?.hostname || 'This machine';
    const unproven: Verdict = { waits: `${name} leads now, and nothing shows that this database is the one it leads on, or one a restore set aside and merged back: ${PERSON}` };
    if (!took) return unproven;
    if (took.kind !== 'ceo') return { waits: `${name} took the server ${timeWords(new Date(took.at), now)} with its copy that followed the leader, not with this database: nothing shows where this database's rows went, so ${PERSON}` };
    return (await this.sinceTakeover(row, name, took.at, now)) ?? unproven;
  }

  /* After a takeover the CEO chose, what the restores since the merge began show: nothing when no proof of either way. */
  private async sinceTakeover(row: MergeRow, name: string, tookAt: string | Date, now: Date): Promise<Verdict | null> {
    const q = queryOf(this.ctx.db);
    /* A restore since the merge began and before the takeover may have brought this merge back after it ended. */
    const [between] = await q<{ at: string | Date }>('SELECT at FROM net.restores WHERE at >= $1::timestamptz AND at < $2::timestamptz ORDER BY at LIMIT 1', [row.created_at, tookAt]);
    if (between) return { waits: `A restore of ${timeWords(new Date(between.at), now)} came after this merge began and before ${name} took the server: nothing shows that the database it took the server with holds this one's rows, so ${PERSON}` };
    /* A restore stamped the very moment the machine took the server may have set its database aside: it counts. */
    const [restore] = await q<{ at: string | Date; kept: string | null }>('SELECT at, kept FROM net.restores WHERE at >= $1::timestamptz ORDER BY at LIMIT 1', [tookAt]);
    if (!restore) return { done: `${name} leads on this database itself since ${timeWords(new Date(tookAt), now)}, as the CEO chose: its rows are the company server's rows.` };
    if (!restore.kept) return null;
    /* Gone unread: discover() runs first, so a database not on this server any more is already marked so. */
    const [kept] = await q<{ label: string; status: MergeRow['status']; merged: boolean }>(
      'SELECT label, status, merged_at IS NOT NULL AS merged FROM net.merges WHERE source = $1',
      [`${KEPT}${restore.kept}`],
    );
    return keptVerdict(`A restore of ${timeWords(new Date(restore.at), now)} set this database aside as ${restore.kept}`, kept);
  }

  /* A copy that never wrote is merged by its ids alone, and one that holds only what the CEO left out is left out
     with it: whether either was so. Anything else goes the whole way. */
  private async byIds(row: MergeRow, port?: number): Promise<boolean> {
    const q = queryOf(this.ctx.db);
    const source = await this.open(row, port);
    let found: Awaited<ReturnType<typeof fastWay>>;
    try {
      found = await fastWay(this.ctx.db, source);
    } finally {
      await source.close();
    }
    if (found.way === 'fast') await q("UPDATE net.merges SET status = 'merged', merged_at = now(), error = NULL WHERE id = $1::uuid AND status = 'pending'", [row.id]);
    else if (found.way === 'left_out') await q("UPDATE net.merges SET status = 'done', done_at = now(), error = $2 WHERE id = $1::uuid AND status = 'pending'", [row.id, LEFT_OUT(timeWords(found.restoreAt!, this.now()))]);
    return found.way !== 'whole';
  }

  private async apply(row: MergeRow, port?: number): Promise<void> {
    const [company] = await queryOf(this.ctx.db)<{ id: string }>('SELECT id FROM public.companies LIMIT 1');
    if (!company) throw new MergeRefused('This Hornhoof has no company to bring anything back into.');
    const { source } = await this.readable(row, port);
    try {
      await runMerge(this.ctx.db, { id: row.id, label: row.label, kept: row.source.startsWith(KEPT), companyId: company.id }, source, { log: line => this.ctx.log.info(line), files: this.ctx.files });
    } finally {
      await source.close();
    }
    /* What the merge wrote woke nobody: the screens are told once to read again. */
    this.ctx.bus.publish(company.id, { type: 'org' });
  }

  private async check(row: MergeRow, port?: number): Promise<void> {
    const q = queryOf(this.ctx.db);
    const { source, upgraded } = await this.readable(row, port);
    let checked: Awaited<ReturnType<typeof complete>>;
    try {
      checked = await complete(this.ctx.db, row.id, source);
    } finally {
      await source.close();
    }
    /* A database merged from a working copy says so: its machine keeps it, as only a person may remove it. */
    const done = `UPDATE net.merges SET status = 'merged', merged_at = now(), error = NULL,
      counts = CASE WHEN $2::boolean THEN COALESCE(counts, '{}'::jsonb) || '{"upgraded": true}'::jsonb ELSE counts END
      WHERE id = $1::uuid AND status = 'applied'`;
    if (checked.ok) await q(done, [row.id, upgraded]);
    else await q('UPDATE net.merges SET error = $2 WHERE id = $1::uuid', [row.id, `Not complete yet: ${checked.missing.map(lost => `${lost.table} ${JSON.stringify(lost.key)}`).join(', ')}`]);
  }

  /* The orchestrator's task for each merge that left him something. A merge that left nothing wants none any more; with
     no orchestrator that can take one now it is asked again at the next look. Neither the drop of the database nor
     the CEO's conflicts wait for it. */
  private async tasks(): Promise<void> {
    const q = queryOf(this.ctx.db);
    const wanting = await q<{ id: string }>("SELECT id FROM net.merges WHERE task_wanted AND task_id IS NULL AND status IN ('applied', 'merged', 'done') ORDER BY created_at, source");
    for (const row of wanting) {
      try {
        const task = await taskFor(this.ctx, row.id);
        if (task) await q('UPDATE net.merges SET task_id = $2::uuid WHERE id = $1::uuid', [row.id, task]);
        else await q('UPDATE net.merges SET task_wanted = false WHERE id = $1::uuid', [row.id]);
      } catch (err) {
        this.ctx.log.warn({ error: loggable(err) }, 'Could not give the orchestrator the task of a merge. Trying again in a minute.');
      }
    }
  }

  /* A database that was merged, or is left out, goes once it is saved as a bundle, or holds nothing to save. The
     machine whose upload it was is told to wipe first: what it held is on the leader and in a bundle now. */
  private async drops(): Promise<void> {
    const q = queryOf(this.ctx.db);
    const ready = await q<{ id: string; source: string; machine: string | null }>(
      `SELECT m.id, m.source, m.machine FROM net.merges m WHERE m.status IN ('merged', 'removing') AND (m.source LIKE 'kept:%' OR m.source LIKE 'upload:%')
         AND (m.fork IS NULL OR EXISTS (SELECT 1 FROM net.backups b WHERE b.id = m.fork)) ORDER BY m.created_at`,
    );
    for (const row of ready) {
      const name = databaseOf(row.source);
      if (!name) continue;
      try {
        if (row.source.startsWith(UPLOAD) && row.machine) await q("UPDATE public.machines SET upload_state = 'kept' WHERE id = $1::uuid AND upload_state = 'received'", [row.machine]);
        await this.kept.drop(name);
        await q("UPDATE net.merges SET status = 'done', done_at = now() WHERE id = $1::uuid", [row.id]);
      } catch (err) {
        this.ctx.log.warn({ error: loggable(err) }, 'Could not remove a database a restore kept or a machine uploaded. Trying again in a minute.');
      }
    }
  }
}
