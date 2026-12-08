import { constants, copyFileSync, existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { z } from 'zod';
import type { CopyError, CopyState } from '../../db/schema.js';
import { DB_DOOR_PORT } from '../../net/db-door.js';
import { KEEP_STAMP_SQL, MACHINE_SOURCE_SQL } from '../merge/source.js';
import type { AppliedLed, SavingWait } from './led.js';
import type { Sql } from './lease-store.js';
import { reasonOf, writePrivately } from './machine-keys.js';
import { joinSlot } from './promote.js';
import { ensureReplica, PUBLICATION, REPLICA_ROLE } from './replica.js';
import { ident, literal } from './sql-words.js';

/* In the control folder: what the copy maker asks its updater for, the leader's schema loaded into a database here.
   The updater answers in schema/<attempt>.done or .failed, and removes the request. */
export const SCHEMA_FILE = 'schema.json';
export const SCHEMA_DIR = 'schema';
/* In the keeper's own folder: how far the copy has come, so a keeper that starts goes on from there. */
export const COPY_STATE = 'copy-state.json';
/* A subscription that stopped is enabled again for this long before its attempt is given up. */
export const ENABLE_FOR_MS = 600_000;
/* Under this much free disk a subscription that stopped is taken to have stopped for want of room. */
export const DISK_FULL = 2 ** 30;
/* The database a copy is made again in, beside the one that is still read. */
export const NEXT_DB = 'hornhoof_next';
/* Kept old databases set aside on a machine instead of being dropped automatically (#2410, #2411). */
export const OLD_DB_NAME_SQL = '^hornhoof_old_[0-9]{8}t[0-9]{6}(_[1-9][0-9]{0,8})?$';
/* The name of a working copy a merge makes on the leader's own Postgres, one for each merge, as a pattern of Postgres. */
export const MERGE_COPY_NAME = '^hornhoof_merge_[0-9a-f]{32}$';
/* A slot the leader does not list any more counts as gone after this many views in a row said so. */
export const MISSING_VIEWS = 2;
/* After this many views in a row of a new leader that name no slot for it, a copy is made again from that leader. */
export const MOVED_VIEWS = 2;
const ENABLE_EVERY_MS = 60_000;
/* How often the saver of a database that led is asked to go on. */
const SAVE_EVERY_MS = 10_000;
const RETRY_MS = 600_000;
/* The longest an attempt waits after attempts were given up in a row, each twice as long as the one before. */
const RETRY_MAX_MS = 7_200_000;
/* How many times in one attempt its subscription may be stopped by an error and enabled again, whatever got through
   between two cuts. A link that cuts this often loads the leader with a new slot and a new snapshot each time, and
   holds its log back for the copy, so the attempt is given up. */
export const MAX_CUTS = 30;
/* How many attempts in a row may be given up before the copy is parked: no more are made for a while, and its slots on
   the leader are dropped. */
export const MAX_GIVEN = 4;
/* How long a copy must have been whole before the attempts given up ahead of it stop counting. */
export const STABLE_MS = 3_600_000;
/* How long a copy given up for failing stands before it is tried again by itself: twice as long after each further
   attempt given up, a day at most. */
export const PARKED_MS = 3_600_000;
const PARKED_MAX_MS = 86_400_000;
/* An attempt whose first copy takes no more table through and whose database grows by less than this in this long is
   given up, though nothing stopped it: a table that starts again and again from its first row, because a link breaks
   it each time, holds a slot and a snapshot of the leader for as long as it goes on. */
export const STALL_MS = 7_200_000;
export const STALL_BYTES = 8 * 2 ** 20;
const OTHER_VERSION = 'the company server runs another version of the database';
const SLOT_LOST = 'the company server no longer keeps what this copy had still to read';
const STOPPED = 'its changes stopped coming in and would not start again';
const MOVED = 'the company server moved to a machine that does not hold a place for this copy';
/* How long the app gets to read that it is off before the databases change places. */
const OFF_FOR_MS = 2_000;
const FIRST_DB = 'hornhoof';
const LEADER_DB = 'hornhoof';
const PASSFILE = 'replica.pgpass';
/* How long a statement of the copy's Postgres that asks the leader something may wait for its answer: under the
   20 seconds a keeper waits for any statement of its own. */
const LEADER_WAIT_MS = 10_000;
/* Where a subscription that is given up and could not reach the leader in time is pointed, so its drop asks the leader
   nothing more: a folder that is not there, which no connection gets through. */
const NOWHERE = 'host=/nonexistent';
/* The origins of tables whose first copy was broken off and that no worker uses now: Postgres names a table's origin
   pg_<subscription>_<table>, and a table whose rows were going over when a cut came stays at data copy. */
const LEFT_ORIGINS = `SELECT o.roname::text AS name FROM pg_replication_origin o JOIN pg_subscription_rel r ON o.roname = format('pg_%s_%s', r.srsubid, r.srrelid)
  WHERE r.srsubid = $1::oid AND r.srsubstate = 'd' AND NOT EXISTS (SELECT FROM pg_stat_subscription w WHERE w.subid = r.srsubid AND w.relid = r.srrelid)`;
/* The leader's slots of the same tables, by the name Postgres gives them: pg_<subscription>_sync_<table>_<this database
   server's system id>. Postgres makes a table's slot anew when its first copy starts again, so the old one only takes a
   place on the leader: the copy names them in its report, and the leader drops them. */
const LEFT_SLOTS = `SELECT format('pg_%s_sync_%s_%s', r.srsubid, r.srrelid, (SELECT system_identifier FROM pg_control_system())) AS name FROM pg_subscription_rel r
  WHERE r.srsubid = $1::oid AND r.srsubstate = 'd' AND NOT EXISTS (SELECT FROM pg_stat_subscription w WHERE w.subid = r.srsubid AND w.relid = r.srrelid) ORDER BY r.srrelid`;
/* Whether a file is there, by its path. Its size is asked, and not the whole answer: a row is null to Postgres
   unless every field of it is set, and a file's time of creation never is on Linux. */
export const PASSFILE_THERE = 'SELECT (pg_stat_file($1, true)).size IS NOT NULL AS there';

/* What a copy says of itself in its keeper's report. at: the leader's pulse it holds. name: the name of its
   subscription, its slot on the leader and its connection there. old: the attempt whose database waits to be merged. */
/* old.led: the number of the term the old database led the company under, when it did. left: while the first copy is
   made, the leader's slots of its tables whose first copy broke off, for the leader to drop; none said while there are
   none. */
export type CopyReport = {
  schema?: SchemaAttempt; state: CopyState; progress: number | null; error: CopyError | null; at: string | null; name: string | null; old: { attempt: number; led?: number } | null; left?: string[];
  saving?: { waiting: SavingWait; since: string };
  /* A copy that was given up: since when, after how many attempts in a row, and why: it failed again and again, or the
     path from the leader to this machine is too slow or too late for it. */
  gaveUp?: { since: string; attempts: number; why: ParkedWhy };
  /* The copy's state file on disk could not be read or parsed: parked without resetting or deleting anything (#2411). */
  stopped?: { why: 'state'; since: string };
};
export type KeptOldDatabase = { name: string; bytes: number; createdAt: string; why: 'unmarked' | 'upgraded' | 'led' };
/* What the leader says of the copy in its view. slot: its slot there. leaderSize: the size of the leader's database.
   migrations: how many the leader's schema has. old: how far the leader is with reading the copy's old database.
   upload: what a machine that stopped holding the data still owes: what it holds, nothing while the leader reads that, or
   its wipe. lastAttempt: the attempt the machine's row names its copy by; null where it never kept one. leader: the
   network id of the leader whose view this is. join: the slot that leader made for this machine when it took the
   server in a planned switch, for a copy that held everything the leader before had written; none else. applied: how
   far a handover from this machine applied its log on the server. A leader of a build before names none of the last three.
   uploadWhy: why a machine that owes an upload stopped holding the data: its owner sees the whole company no more, or the
   ranking gave its copy to other machines; a leader of a build before names none. */
export const UPLOAD_WHYS = ['scope', 'ranked'] as const;
export type UploadWhy = (typeof UPLOAD_WHYS)[number];
export type CopyOrder = {
  slot: 'ok' | 'lost' | 'missing' | null; leaderSize: number | null; migrations: number | null; old: 'waiting' | 'merged' | 'done' | null; upload: 'waiting' | 'received' | 'wipe' | null;
  uploadWhy?: UploadWhy;
  lastAttempt: number | null;
  leader?: string;
  join?: string | null;
  applied?: AppliedLed | null;
  /* The CEO asked for the copy again by hand: a keeper that gave it up makes a new one. */
  retry?: true;
  /* The path from the leader to this machine is measured too weak for a copy that is not whole: slow or late. */
  weak?: 'slow' | 'late';
  /* The leader merged the old database from a working copy, as its version was older: it stays on this machine, under
     the name of this moment, and only a person removes it. */
  keepOld?: string;
};
/* Whether the leader merged the old database, as its word says. */
const mergedThere = (order: CopyOrder | null): boolean => order !== null && (order.keepOld !== undefined || order.old === 'merged' || order.old === 'done');
/* The leader's own record of the merge of this machine's old database, as a copy that follows it holds it: how far it is,
   and the name of the moment it was merged under when it was merged from a working copy, as the leader says it. */
const MERGE_OF = `SELECT g.status, CASE WHEN g.counts ->> 'upgraded' = 'true' THEN ${KEEP_STAMP_SQL} END AS keep
  FROM net.merges g JOIN public.machines m ON g.source = ${MACHINE_SOURCE_SQL} WHERE lower(m.network_id) = lower($1)`;
const KEEP_STAMP = /^[0-9]{8}t[0-9]{6}$/;
export type MergeRecord = { status: string; keep: string | null };
/* That record, read on a database that follows the leader, of the machine of this network id; none while it has none. */
export async function mergeRecord(sql: Sql, networkId: string): Promise<MergeRecord | undefined> {
  return (await sql.query<MergeRecord>(MERGE_OF, [networkId])).rows[0];
}
/* Whether the merge that record tells of ended, and the name the old database stays under when it was merged from a
   working copy. One merged so whose name is not one of a moment has not ended yet: its database goes nowhere. */
function mergeEnd(merge: MergeRecord | undefined): { ended: boolean; keep: string | null } {
  if (merge?.keep) return KEEP_STAMP.test(merge.keep) ? { ended: true, keep: merge.keep } : { ended: false, keep: null };
  return { ended: merge?.status === 'merged' || merge?.status === 'done', keep: null };
}

type Closable = Sql & { close(): Promise<void> };
const SchemaAttempt = z.object({ attempt: z.number().int().min(1), since: z.iso.datetime() });
type SchemaAttempt = z.infer<typeof SchemaAttempt>;

const ParkedWhy = z.enum(['failed', 'slow', 'late']);
type ParkedWhy = z.infer<typeof ParkedWhy>;
/* How many of the marks this keeper put on databases it made are remembered: a database whose mark was forgotten is
   kept under another name rather than dropped. */
const MADE_MAX = 8;

const Kept = z.object({
  attempt: z.number().int().min(1),
  database: z.string().regex(/^[a-z_][a-z0-9_]{0,62}$/),
  phase: z.enum(['schema', 'grant', 'subscribe', 'sync', 'ready', 'detach', 'drop', 'join', 'parked']),
  /* The slot of the leader this copy joins, with no copy of the data, while the phase is join. */
  slot: z.string().regex(/^copy_[0-9a-f]{16}_[0-9]{1,9}$/).nullable().default(null),
  /* The leader this copy was made on or last joined, by its network id; none in a file of before. */
  leader: z.string().nullable().default(null),
  /* Another leader whose views named no slot for this copy, and how many of its views in a row did so. */
  moved: z.object({ leader: z.string(), views: z.number().int().min(1) }).nullable().default(null),
  /* How many migrations the schema this copy was made with has. */
  migrations: z.number().int().nullable().default(null),
  /* No request for a schema before this moment: an attempt failed, and the next one waits. */
  notBefore: z.string().nullable().default(null),
  /* The first request in a series of attempts, kept until the schema has loaded. */
  schema: SchemaAttempt.nullable().default(null),
  /* The attempt whose database, the one that is read, waits for the leader to merge it while a new copy is made beside
     it, and the count of migrations that one was made with. */
  old: z.object({ attempt: z.number().int().min(1), migrations: z.number().int().nullable(), led: z.number().int().min(0).optional() }).nullable().default(null),
  /* Whether the leader listed this attempt's slot once, and how many views in a row have not since. */
  seen: z.boolean().default(false),
  missing: z.number().int().min(0).default(0),
  /* The step of the swap that runs, the stamp the old database goes by, and when the app was told to stand still. */
  swap: z.enum(['off', 'disable', 'rename', 'enable', 'drop_sub', 'drop_db', 'read']).nullable().default(null),
  stamp: z.string().regex(/^[0-9]{8}t[0-9]{6}$/).nullable().default(null),
  /* The old database of this swap stays on the machine. */
  stays: z.boolean().default(false),
  /* The name of a moment the leader said the old database stays under, written down when it is first heard: before the
     swap gives it that name, nothing wipes it either. */
  keepOld: z.string().regex(/^[0-9]{8}t[0-9]{6}$/).nullable().default(null),
  swapAt: z.string().nullable().default(null),
  /* How many attempts in a row were given up since the copy was last whole for an hour, those an update of the server
     ended left out: the next waits the longer, and the one at the limit parks the copy. */
  given: z.number().int().min(0).default(0),
  /* The leader's count of migrations an attempt was last ended for without counting it: an update ends one for nothing,
     and the same count a second time is no update. */
  updated: z.number().int().nullable().default(null),
  /* How many times this attempt's subscription was stopped by an error and enabled again. */
  cuts: z.number().int().min(0).default(0),
  /* The most a first copy had reached, as tables through and bytes, and when: an attempt that goes no further for two
     hours is given up. */
  best: z.object({ ready: z.number().int().min(0), size: z.number().min(0), at: z.string() }).nullable().default(null),
  /* When the copy last held every table, which starts the hour that clears the attempts given up before. */
  readyAt: z.string().nullable().default(null),
  /* The copy was given up: since when, and after how many attempts. Nothing more is made until it is tried again. */
  parked: z.object({ since: z.string(), attempts: z.number().int().min(0), why: ParkedWhy.default('failed') }).nullable().default(null),
  /* The marks this keeper put on the databases it made, each written down as it made one: only a database that carries
     one of them is ever dropped. A build of before reads past them, and writes none. */
  made: z.array(z.string().regex(/^copy_[0-9a-f]{16}_[0-9]{1,9}$/)).max(MADE_MAX).default([]),
});
type Kept = z.infer<typeof Kept>;
type Subscription = { name: string; oid: number; enabled: boolean; slot: string | null };

export type CopyMakerOptions = {
  /* The owner's connection to the database postgres of this machine. */
  admin: Sql;
  /* A new connection of the owner's to a database of this machine. */
  db: (database: string) => Closable;
  controlDir: string;
  dir: string;
  networkId: string;
  /* The password of the replica role, which the schema's request and the role in each new database need. */
  password: string;
  diskFree: () => number | null;
  /* Whether this machine promised the machine that leads to wait for its update, and the promise holds. */
  updating?: () => boolean;
  /* What saves a database of this machine that led the company, before its copy is made again: asked every ten
     seconds until it is done. state: the term the database led under, and why its dump failed when it did. Without
     it such a database stops the copy, and is never touched. */
  saver?: {
    tick(applied?: AppliedLed | null): Promise<void>;
    done(): boolean;
    state(): { term: number; failed: string | null; skipped?: boolean; waiting?: SavingWait; since?: string } | null;
    forget(): void;
  };
  log: (line: string) => void;
  now?: () => Date;
  /* Where the copy's database finds the leader's: the keeper's door, unless a test names the leader itself. */
  publisher?: { host: string; port: number };
};

/* The name a copy's subscription, its slot and its connection go by: the machine's id and the attempt. An attempt that
   failed never lends its name to the next, so a slot name is never used twice. */
export function copyName(networkId: string, attempt: number): string {
  return `copy_${networkId.slice(0, 16).toLowerCase()}_${attempt}`;
}

/* A moment as the name of a database holds it: YYYYMMDDtHHMMSS, in UTC. */
export const stampOf = (at: Date): string => at.toISOString().replace(/[-:]/g, '').replace('T', 't').slice(0, 15);

const OLD_STAMP_MATCH = /^hornhoof_old_(([0-9]{4})([0-9]{2})([0-9]{2})t([0-9]{2})([0-9]{2})([0-9]{2}))(?:_[1-9][0-9]{0,8})?$/;

function parseOldStamp(name: string): { stamp: string; createdAt: string } | null {
  const found = OLD_STAMP_MATCH.exec(name);
  if (!found) return null;
  const iso = `${found[2]}-${found[3]}-${found[4]}T${found[5]}:${found[6]}:${found[7]}.000Z`;
  const ms = Date.parse(iso);
  return !Number.isNaN(ms) && new Date(ms).toISOString() === iso ? { stamp: found[1]!, createdAt: iso } : null;
}

const unparsedReport = (since: string): CopyReport => ({
  state: 'stopped', progress: null, error: 'setup', at: null, name: null, old: null, stopped: { why: 'state', since },
});
const isMissingFile = (err: unknown): boolean => (err as NodeJS.ErrnoException | null)?.code === 'ENOENT';
const readFailureWhy = (err: unknown): string => (err instanceof SyntaxError ? 'invalid JSON' : reasonOf(err));
const schemaIssuesWhy = (issues: z.core.$ZodIssue[]): string =>
  issues.map(issue => `${issue.path.join('.') || 'state'}: ${issue.message}`).join('; ');
/* What every released build reads: one of 0.44 takes no count of attempts given up below 1. */
const rollbackSafe = (kept: Kept): Kept => (kept.parked && kept.parked.attempts < 1 ? { ...kept, parked: { ...kept.parked, attempts: 1 } } : kept);
/* How long a copy given up for failing after this many attempts in a row stands before it is tried again. */
const parkedFor = (attempts: number): number => Math.min(PARKED_MS * 2 ** Math.max(0, attempts - MAX_GIVEN), PARKED_MAX_MS);

/* Makes this machine's copy of the company's database and keeps it: the leader's schema, loaded by the updater, then a
   subscription to the leader's publication, which copies every row and follows every change from then on. A copy that
   broke is made again in a database beside the old one, which goes on being read until the new one holds everything
   and the leader has read what the old one holds; then the two change places. One step with each tick, each written
   down first, so nothing is done twice and nothing is left half done. It never touches a database that once led the
   company, and never drops one the leader has not read. */
export class CopyMaker {
  private kept: Kept;
  /* Nothing is written down of a copy yet: the first attempt's number waits for the leader's word. */
  private fresh = false;
  /* The state file on disk could not be read or parsed: nothing is reset or dropped while it stays so. */
  private unparsed = false;
  private unparsedSince: string | null = null;
  /* The last list of kept old databases the leader said to drop that was acted on, and those Postgres refused, each
     said once while it refuses. */
  private dropsHeard: readonly string[] | null = null;
  private dropsRefused = new Set<string>();
  private open: { database: string; sql: Closable } | null = null;
  /* The connection to the copy that is still read while the next one is made beside it. */
  private beside: Closable | null = null;
  private said: CopyReport;
  private busy = false;
  private disabledSince: number | null = null;
  private savedAt: number | null = null;
  private lastApplied: string | null = null;
  private enabledAt = 0;
  /* When this keeper last saw the subscription of a whole copy stopped, or none: the hour that clears the attempts given
     up before counts from then too. */
  private haltedAt: number | null = null;
  private failing = false;
  private lastOrder: CopyOrder | null = null;
  /* How many tables of which subscription had got through their first copy at the last look. */
  private through: { oid: number; ready: number } | null = null;
  /* Whether the working copies of merges left on this machine were looked for since this keeper started. */
  private swept = false;

  constructor(private readonly opts: CopyMakerOptions) {
    this.kept = this.readInitial();
    this.said = this.unparsed ? unparsedReport(this.unparsedSince!) : this.making(null);
  }

  /* Null before the first attempt has its number: nothing is said of a copy until then, so the row keeps the name of
     the copy the machine kept before. */
  report(): CopyReport | null {
    if (this.fresh) return null;
    return this.kept.schema ? { ...this.said, schema: this.kept.schema } : this.said;
  }

  /* What its app may do: read once the copy holds every table, also while a new copy is made beside it; nothing before
     that, and nothing while the two databases change places. A copy that is parked takes nothing more, so what it
     holds only grows older: its app reads nothing until the copy is tried again. */
  mode(): 'off' | 'read' {
    if (this.unparsed || this.kept.parked) return 'off';
    if (this.kept.swap) return ['off', 'disable', 'rename'].includes(this.kept.swap) ? 'off' : 'read';
    return this.kept.phase === 'ready' || this.kept.old !== null ? 'read' : 'off';
  }

  /* The copy takes nothing more from the leader: every subscription of its databases is disabled, and stays, with its
     slot, so nothing of what the copy holds changes while it is read. For a machine that stops holding the data. */
  async halt(): Promise<void> {
    try {
      for (const database of [FIRST_DB, NEXT_DB]) {
        if (!(await this.exists(database))) continue;
        const sql = this.on(database);
        for (const sub of await this.subscriptions(sql)) if (sub.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} DISABLE`);
      }
    } finally {
      await this.close();
    }
  }

  /* The machine this copy was made on or last joined, by its network id; none before a view named one. */
  leader(): string | null {
    return this.unparsed ? null : this.kept.leader;
  }

  /* The count of migrations the copy's schema was made with; null before it has one. */
  migrations(): number | null {
    return this.unparsed ? null : this.kept.migrations;
  }

  /* One step. A step that fails is said once an outage, and the next tick tries it again. */
  async tick(order: CopyOrder | null, dropOld?: readonly string[]): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      await this.applyDropOld(dropOld);
      if (this.retryUnparsed(order) || this.startFresh(order)) return;
      this.heard(order);
      this.heardKeep(order);
      /* While this machine waits for the leader's update, the copy stays as it is: nothing of it is made, made again,
         swapped or started, and a subscription that stands still counts toward nothing. What the leader's views said
         meanwhile is kept, and the first step after the wait acts on it. */
      if (this.opts.updating?.()) {
        this.disabledSince = null;
        return;
      }
      await this.sweepMergeCopies();
      await this.step(order);
      this.failing = false;
    } catch (err) {
      if (!this.failing) this.opts.log(`The copy of the company's database could not go on: ${reasonOf(err)}`);
      this.failing = true;
      await this.close();
    } finally {
      this.busy = false;
    }
  }

  async stop(): Promise<void> {
    await this.close();
  }

  private now(): number {
    return (this.opts.now?.() ?? new Date()).getTime();
  }

  private name(attempt = this.kept.attempt): string {
    return copyName(this.opts.networkId, attempt);
  }

  /* A machine that kept a copy before and was wiped starts above the attempt its row still names, so no slot,
     connection or merge of the old copy shares its name with the new one. Until the leader says which that was,
     nothing is asked. */
  private startFresh(order: CopyOrder | null): boolean {
    if (!this.fresh) return false;
    if (!order) return true;
    this.keep({ attempt: (order.lastAttempt ?? 0) + 1 });
    this.fresh = false;
    this.said = this.making(null);
    return false;
  }

  private readInitial(): Kept {
    return this.parseStateFile(true) ?? Kept.parse({ attempt: 1, database: FIRST_DB, phase: 'parked' });
  }

  private parseStateFile(allowMissing: boolean): Kept | null {
    let raw: string;
    try {
      raw = readFileSync(join(this.opts.dir, COPY_STATE), 'utf8');
    } catch (err) {
      if (allowMissing && isMissingFile(err)) {
        this.fresh = true;
        return Kept.parse({ attempt: 1, database: FIRST_DB, phase: 'schema' });
      }
      this.parkUnparsed(readFailureWhy(err));
      return null;
    }
    return this.parseKeptJson(raw);
  }

  private parseKeptJson(raw: string): Kept | null {
    try {
      const parsed = Kept.safeParse(JSON.parse(raw));
      if (parsed.success) return this.rewrittenSafe(parsed.data);
      this.parkUnparsed(schemaIssuesWhy(parsed.error.issues));
    } catch (err) {
      this.parkUnparsed(readFailureWhy(err));
    }
    return null;
  }

  /* A file a build of before wrote with what a released build refuses is written again at once, as every build reads it. */
  private rewrittenSafe(read: Kept): Kept {
    const safe = rollbackSafe(read);
    if (safe === read) return read;
    try {
      writePrivately(join(this.opts.dir, COPY_STATE), JSON.stringify(safe));
    } catch (err) {
      this.opts.log(`This machine's copy state file could not be written again for builds of before: ${reasonOf(err)}`);
    }
    return safe;
  }

  /* The file is neither reset nor written. */
  private parkUnparsed(why: string): void {
    this.fresh = false;
    this.unparsed = true;
    this.unparsedSince ??= new Date(this.now()).toISOString();
    const aside = this.setAside();
    this.opts.log(`This machine's copy state file could not be read (${why}), so the copy stays parked and its database is left untouched${aside ? `; the file is kept as ${aside}` : ''}.`);
  }

  /* A copy of the file that could not be read, beside it under the moment it was found so: one for each content it had,
     however often it is read again. None of a file that cannot be read at all. */
  private setAside(): string | null {
    const { dir } = this.opts;
    try {
      const raw = readFileSync(join(dir, COPY_STATE));
      const same = readdirSync(dir).find(name => name.startsWith(`${COPY_STATE}.unparsed-`) && readFileSync(join(dir, name)).equals(raw));
      if (same) return same;
      const aside = `${COPY_STATE}.unparsed-${stampOf(new Date(this.now()))}`;
      copyFileSync(join(dir, COPY_STATE), join(dir, aside), constants.COPYFILE_EXCL);
      return aside;
    } catch {
      return null;
    }
  }

  private reloadOnRetry(order: CopyOrder): boolean {
    const loaded = this.parseStateFile(false);
    if (!loaded) {
      this.lastOrder = order;
      return false;
    }
    this.unparsed = false;
    this.unparsedSince = null;
    this.kept = loaded;
    this.said = loaded.parked ? this.parkedReport() : this.making(null);
    return true;
  }

  private retryUnparsed(order: CopyOrder | null): boolean {
    if (!this.unparsed) return false;
    if (order?.retry && order !== this.lastOrder && this.reloadOnRetry(order)) return false;
    this.said = unparsedReport(this.unparsedSince ?? new Date(this.now()).toISOString());
    return true;
  }

  private keep(next: Partial<Kept>): void {
    const kept = rollbackSafe({ ...this.kept, ...next });
    writePrivately(join(this.opts.dir, COPY_STATE), JSON.stringify(kept));
    this.kept = kept;
  }

  /* Each view of the leader's counts once, however many ticks pass with it: whether it listed this attempt's slot. */
  private heard(order: CopyOrder | null): void {
    if (!order || order === this.lastOrder) return;
    this.lastOrder = order;
    if (order.leader !== undefined) {
      if (this.kept.leader === null) this.keep({ leader: order.leader });
      else if (order.leader !== this.kept.leader) {
        /* The view of another leader than the one this copy follows says nothing of this copy's slot: it counts only
           toward that leader having no place for it. */
        if (!this.joinOf(order)) this.keep({ moved: { leader: order.leader, views: this.kept.moved?.leader === order.leader ? this.kept.moved.views + 1 : 1 } });
        return;
      } else if (this.kept.moved) this.keep({ moved: null });
    }
    if (order.slot === 'ok' && (!this.kept.seen || this.kept.missing > 0)) this.keep({ seen: true, missing: 0 });
    else if (order.slot === 'missing' && this.kept.seen) this.keep({ missing: this.kept.missing + 1 });
  }

  /* The slot a view names for this machine to join, when it is one of its own name above its attempt: a slot of an
     earlier switch is none. */
  private joinOf(order: CopyOrder | null): { slot: string; attempt: number } | null {
    const found = /^(copy_[0-9a-f]{16})_([0-9]{1,9})$/.exec(order?.join ?? '');
    if (!found || `${found[1]}_1` !== copyName(this.opts.networkId, 1) || Number(found[2]) <= this.kept.attempt) return null;
    return { slot: found[0], attempt: Number(found[2]) };
  }

  /* Whether this view is of another leader than the one this copy follows, and whether that leader has now said often
     enough that it holds no place for this copy. */
  private elsewhere(order: CopyOrder | null): { moved: boolean } | null {
    if (order?.leader === undefined || this.kept.leader === null || order.leader === this.kept.leader) return null;
    return { moved: this.kept.moved?.leader === order.leader && this.kept.moved.views >= MOVED_VIEWS };
  }

  /* The same, and once that leader has said often enough that it holds no place for this copy, the copy is of that
     leader from now on. */
  private moving(order: CopyOrder | null): { moved: boolean } | null {
    const elsewhere = this.elsewhere(order);
    if (elsewhere?.moved) this.keep({ leader: order!.leader, moved: null });
    return elsewhere;
  }

  /* One connection to a database of the copy, opened anew after it was closed. */
  private on(database: string): Closable {
    if (this.open?.database === database) return this.open.sql;
    void this.open?.sql.close().catch(() => undefined);
    this.open = { database, sql: this.opts.db(database) };
    return this.open.sql;
  }

  private async close(): Promise<void> {
    const [open, beside] = [this.open, this.beside];
    this.open = null;
    this.beside = null;
    await open?.sql.close().catch(() => undefined);
    await beside?.close().catch(() => undefined);
  }

  /* Being made, or being made again beside the copy that is still read. */
  private making(progress: number | null, at: string | null = null): CopyReport {
    return { state: this.kept.old ? 'remaking' : 'making', progress, error: null, at, name: this.name(), old: null };
  }

  private stopped(error: CopyError, at: string | null = null): CopyReport {
    return { state: 'stopped', progress: null, error, at, name: this.name(), old: null };
  }

  private async one<R>(sql: Sql, text: string, params?: unknown[]): Promise<R | undefined> {
    return (await sql.query<R>(text, params)).rows[0];
  }

  private async exists(database: string): Promise<boolean> {
    return Boolean(await this.one(this.opts.admin, 'SELECT 1 AS there FROM pg_database WHERE datname = $1', [database]));
  }

  private async step(order: CopyOrder | null): Promise<void> {
    if (this.kept.swap) {
      /* No session of this keeper's own stays on a database that changes its name. */
      const beside = this.beside;
      this.beside = null;
      await beside?.close().catch(() => undefined);
      return this.swap();
    }
    if (this.kept.phase === 'detach') return this.detach();
    if (this.kept.phase === 'drop') return this.drop();
    if (this.kept.phase === 'parked') return this.parked(order);
    const sql = this.on(this.kept.database);
    if (await this.led(sql)) return this.saveLed(order);
    if (order?.weak && ['schema', 'grant', 'subscribe', 'sync'].includes(this.kept.phase)) return this.parkWeak(order.weak);
    if (this.kept.phase === 'join') return this.join(sql, order);
    if (this.kept.phase === 'schema') return this.schema(sql);
    if (this.kept.phase === 'grant') return this.grant();
    if (this.kept.phase === 'subscribe') return this.subscribe(sql, order);
    if (this.kept.phase === 'sync') return this.sync(sql, order);
    return this.ready(sql, order);
  }

  private saverDue(now: number, applied: AppliedLed | null): boolean {
    const key = applied ? `${applied.term}:${applied.lsn}` : null;
    if (key !== null && key !== this.lastApplied) {
      this.lastApplied = key;
      return true;
    }
    return this.savedAt === null || now - this.savedAt >= SAVE_EVERY_MS;
  }

  private savingReport(state: ReturnType<NonNullable<CopyMakerOptions['saver']>['state']>): CopyReport {
    const failed = state?.failed ?? null;
    if (failed) return this.stopped(/No space left on device/.test(failed) ? 'disk_full' : 'setup');
    const saving = state?.waiting && state.since ? { saving: { waiting: state.waiting, since: state.since } } : {};
    return { state: 'saving', progress: null, error: null, at: null, name: this.name(), old: null, ...saving };
  }

  /* The database led the company and no handover ended that: what it holds is saved first, as a backup of the company
     the keeper that leads records, unless the leader already applied every WAL byte it wrote. Then the copy is made
     again beside it, and it is read until the new one is whole; it goes only once the leader merged it. */
  private async saveLed(order: CopyOrder | null): Promise<void> {
    const saver = this.opts.saver;
    if (!saver) {
      this.said = this.stopped('led');
      return;
    }
    const applied = order?.applied ?? null;
    if (!saver.done()) {
      const now = this.now();
      if (this.saverDue(now, applied)) {
        this.savedAt = now;
        await saver.tick(applied);
      }
      this.said = this.savingReport(saver.state());
      if (!saver.done()) return;
    }
    const state = saver.state();
    const led = state?.term;
    this.opts.log(
      state?.skipped
        ? 'The company server already holds everything this machine did while it led. Its copy is made again; the database that led is read until the new one is whole.'
        : 'What this machine did while it led is saved. Its copy is made again; the database that led is read until the new one is whole.',
    );
    this.keep({ old: { attempt: this.kept.attempt, migrations: this.kept.migrations, ...(led === undefined ? {} : { led }) }, attempt: this.kept.attempt + 1, database: NEXT_DB, phase: 'detach', migrations: null, notBefore: null, seen: false, missing: 0 });
    this.disabledSince = null;
  }

  /* Whether the database once held a term of the company that did not end in a handover: such a one is never dropped,
     swapped or written here. A database with no such table never did, and one that handed the server over in a
     planned switch wrote nothing the new leader lacks. */
  private async led(sql: Sql): Promise<boolean> {
    const table = await this.one<{ there: boolean }>(sql, `SELECT to_regclass('net_local.state') IS NOT NULL AS there`);
    if (!table?.there) return false;
    return (await this.one<{ led: boolean }>(sql, `SELECT EXISTS (SELECT FROM net_local.state s WHERE to_jsonb(s) ->> 'handed_lsn' IS NULL) AS led`))?.led === true;
  }

  /* The copy joins the slot the new leader made for it, taking no row again: it holds everything up to where that
     slot begins. Every step is looked at first, so a keeper that starts again in the middle goes on: any other
     subscription goes, parted from its slot; the file the replica role's password is read from is asked of the
     updater when it is not there; then the subscription is made, and the copy follows. */
  private async join(sql: Sql, order: CopyOrder | null): Promise<void> {
    const { slot } = this.kept;
    if (!slot) return this.keep({ phase: 'ready' });
    this.said = this.making(null, await this.pulse(sql));
    for (const sub of await this.subscriptions(sql)) {
      if (sub.name === slot) continue;
      if (sub.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} DISABLE`);
      if (sub.slot) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} SET (slot_name = NONE)`);
      await sql.query(`DROP SUBSCRIPTION ${ident(sub.name)}`);
    }
    const dir = (await this.one<{ data_directory: string }>(sql, 'SHOW data_directory'))?.data_directory;
    if (!dir) throw new Error('the database does not say where its folder is');
    const passfile = `${dir}/${PASSFILE}`;
    if (!(await this.one<{ there: boolean }>(sql, PASSFILE_THERE, [passfile]))?.there) {
      const request = join(this.opts.controlDir, SCHEMA_FILE);
      if (!existsSync(request)) writePrivately(request, JSON.stringify({ attempt: this.kept.attempt, database: this.kept.database, port: this.publisher().port, password: this.opts.password, only: 'passfile' }));
      return;
    }
    await sql.query(`ALTER SYSTEM SET wal_receiver_status_interval = '1s'`);
    await sql.query('SELECT pg_reload_conf()');
    const { host, port } = this.publisher();
    await joinSlot(sql, { name: slot, conninfo: `host=${host} port=${port} dbname=${LEADER_DB} user=${REPLICA_ROLE} passfile=${passfile}` });
    this.disabledSince = null;
    this.keep({ phase: 'ready', readyAt: new Date(this.now()).toISOString(), cuts: 0, slot: null, migrations: await this.ownMigrations(sql), seen: false, missing: 0, moved: null, ...(order?.leader === undefined ? {} : { leader: order.leader }) });
  }

  private firstSchema(): SchemaAttempt {
    return this.kept.schema ?? { attempt: this.kept.attempt, since: new Date(this.now()).toISOString() };
  }

  private rememberSchema(first: SchemaAttempt): void {
    if (!this.kept.schema) this.keep({ schema: first });
  }

  /* The updater loads the leader's schema; until it has, the request waits in the control folder. A load that failed
     is one line, and the next attempt asks ten minutes later under the next number. */
  private async schema(sql: Sql): Promise<void> {
    this.said = this.making(0);
    /* A table in any schema a copy brings, its own net_local too, means the database is not empty. */
    const tables = await this.one<{ there: boolean }>(sql, `SELECT EXISTS (SELECT FROM pg_tables WHERE schemaname IN ('public', 'net', 'net_local')) AS there`);
    if (tables?.there) return this.claimLoadedSchema(sql);
    const { controlDir } = this.opts;
    const failed = join(controlDir, SCHEMA_DIR, `${this.kept.attempt}.failed`);
    const first = this.firstSchema();
    if (existsSync(failed)) return this.noteSchemaFailed(failed, first);
    if (this.kept.notBefore && this.now() < Date.parse(this.kept.notBefore)) return;
    /* An empty database holds nothing yet: from here, only what this attempt brings, so it is marked as this keeper's. */
    if (!(await this.madeHere(this.kept.database))) await this.markOwn(this.kept.database);
    const request = join(controlDir, SCHEMA_FILE);
    this.rememberSchema(first);
    if (existsSync(request)) return;
    const { port } = this.publisher();
    writePrivately(request, JSON.stringify({ attempt: this.kept.attempt, database: this.kept.database, port, password: this.opts.password }));
  }

  /* Tables in the database are this copy's schema only in one this keeper made, or marked while it was empty: any other
     holds what no attempt of this keeper brought, and is kept under another name, with the schema asked for anew. */
  private async claimLoadedSchema(sql: Sql): Promise<void> {
    const { database } = this.kept;
    if (!(await this.madeHere(database))) {
      await this.preserveDb(database, sql);
      return this.createMarkedDb(database);
    }
    const counted = await this.one<{ n: number }>(sql, `SELECT count(*)::int AS n FROM drizzle.__drizzle_migrations`).catch(() => undefined);
    this.keep({ phase: 'grant', migrations: counted?.n ?? null, notBefore: null, schema: null });
  }

  private async noteSchemaFailed(failed: string, first: SchemaAttempt): Promise<void> {
    this.opts.log(`Could not load the company's schema for a copy: ${readFileSync(failed, 'utf8').trim() || 'no reason was given'}`);
    this.keep({ attempt: this.kept.attempt + 1, notBefore: new Date(this.now() + RETRY_MS).toISOString(), schema: first });
  }

  private publisher(): { host: string; port: number } {
    return this.opts.publisher ?? { host: 'keeper', port: DB_DOOR_PORT };
  }

  /* The role's rights are per database, so a merge can read this one too. */
  private async grant(): Promise<void> {
    const { database } = this.kept;
    await ensureReplica(() => this.opts.db(database), this.opts.password);
    this.keep({ phase: 'subscribe' });
  }

  private async subscriptions(sql: Sql): Promise<Subscription[]> {
    const { rows } = await sql.query<Subscription>(
      `SELECT s.subname::text AS name, s.oid::int AS oid, s.subenabled AS enabled, s.subslotname::text AS slot FROM pg_subscription s JOIN pg_database d ON d.oid = s.subdbid WHERE d.datname = current_database() ORDER BY s.subname`,
    );
    return rows;
  }

  private async subscription(sql: Sql, name = this.name()): Promise<Subscription | undefined> {
    return (await this.subscriptions(sql)).find(sub => sub.name === name);
  }

  /* The copy answers the leader each second, so the leader knows within seconds when it falls silent. The password is
     read from a file in the database's own folder, so no statement holds it. A subscription of that name already
     there counts as made. */
  private async subscribe(sql: Sql, order: CopyOrder | null): Promise<void> {
    const other = await this.otherSchema(sql, order);
    if (other !== null) return this.schemaChanged(other);
    if (!(await this.subscription(sql))) {
      await sql.query(`ALTER SYSTEM SET wal_receiver_status_interval = '1s'`);
      await sql.query('SELECT pg_reload_conf()');
      const dir = (await this.one<{ data_directory: string }>(sql, 'SHOW data_directory'))?.data_directory;
      if (!dir) throw new Error('the database does not say where its folder is');
      const { host, port } = this.publisher();
      const conninfo = `host=${host} port=${port} dbname=${LEADER_DB} user=${REPLICA_ROLE} passfile=${dir}/${PASSFILE}`;
      await sql.query(
        `CREATE SUBSCRIPTION ${ident(this.name())} CONNECTION ${literal(conninfo)} PUBLICATION ${ident(PUBLICATION)} WITH (copy_data = true, synchronous_commit = 'local', binary = false, streaming = off, disable_on_error = true)`,
      );
    }
    this.disabledSince = null;
    this.keep({ phase: 'sync', seen: false, missing: 0, best: null });
  }

  /* A subscription that stopped is enabled again once a minute. How long it has been stopped for, in a row: one that was
     enabled again holds only once it still runs a minute later, so one that stops on its first error each time it
     starts, however often a look finds it running in between, counts as stopped all along, and is given up. A first
     copy that got a table through since, as one between two cuts of a slow link, has not stood still: see moves. */
  private async stoppedFor(sql: Sql, sub: Subscription): Promise<number> {
    const now = this.now();
    if (sub.enabled) {
      if (now - this.enabledAt >= ENABLE_EVERY_MS) this.disabledSince = null;
      return 0;
    }
    this.disabledSince ??= now;
    if (now - this.enabledAt >= ENABLE_EVERY_MS) {
      this.enabledAt = now;
      await this.freeOrigins(sql, sub.oid);
      await sql.query(`ALTER SUBSCRIPTION ${ident(this.name())} ENABLE`);
      this.keep({ cuts: this.kept.cuts + 1 });
    }
    return now - this.disabledSince;
  }

  /* A cut stops a subscription with each table whose rows were going over, and Postgres keeps such a table's origin
     until the table is through. The next start begins other tables first, each with an origin of its own, so cut after
     cut the copy's Postgres runs out of them and no table starts any more. One that no worker uses goes before the
     subscription starts again: the table's next copy begins from its first row all the same, and makes it anew. */
  private async freeOrigins(sql: Sql, oid: number): Promise<void> {
    const { rows } = await sql.query<{ name: string }>(LEFT_ORIGINS, [oid]);
    for (const { name } of rows) await sql.query('SELECT pg_replication_origin_drop($1)', [name]);
  }

  /* The pulse of the leader a database holds, in the leader's own clock; none before its first. */
  private async pulse(sql: Sql): Promise<string | null> {
    const pulse = await this.one<{ at: Date | string }>(sql, 'SELECT at FROM net.pulse').catch(() => undefined);
    return pulse ? new Date(pulse.at).toISOString() : null;
  }

  /* The first copy of every table. Its progress is this database's size over the leader's, never a whole hundred
     before every table is through. */
  private async sync(sql: Sql, order: CopyOrder | null): Promise<void> {
    const sub = await this.subscription(sql);
    if (!sub) return this.keep({ phase: 'subscribe' });
    /* While the server moved and the new leader has not said its word yet, nothing is given up; once it has, the first
       copy this machine was still making is begun anew, from that leader. */
    const elsewhere = this.moving(order);
    /* The leader's schema changed while its rows were copied, as with an update that added a column: a subscription
       enabled again would stop on the first row of that table, so it is not, and the next attempt loads the schema the
       leader has now. */
    const other = elsewhere ? null : await this.otherSchema(sql, order);
    if (other !== null) return this.schemaChanged(other);
    const tables = await this.tables(sql, sub.oid);
    const stopped = await this.stoppedFor(sql, sub);
    const why = elsewhere ? (elsewhere.moved ? MOVED : null) : this.stuck(order, stopped);
    if (why) return this.giveUp(why);
    if (tables.total > 0 && tables.ready === tables.total) {
      this.keep({ phase: 'ready', cuts: 0, readyAt: new Date(this.now()).toISOString() });
      return this.ready(sql, order);
    }
    const size = Number((await this.one<{ size: number }>(sql, 'SELECT pg_database_size(current_database())::float8 AS size'))?.size ?? 0);
    if (this.stalled(tables.ready, size)) return this.giveUp('its first copy got no further for two hours');
    const progress = order?.leaderSize ? Math.min(99, Math.floor((size * 100) / order.leaderSize)) : 0;
    /* While it is made again, the copy that is read says how far it reaches. */
    this.said = { ...this.making(progress, this.kept.old ? await this.oldPulse() : null), ...(await this.leftSlots(sql, sub.oid)) };
  }

  /* Why a first copy cannot be made whole any more, or nothing. */
  private stuck(order: CopyOrder | null, stopped: number): string | null {
    if (order?.slot === 'lost') return SLOT_LOST;
    if (stopped >= ENABLE_FOR_MS) return STOPPED;
    return this.kept.cuts >= MAX_CUTS ? `its subscription was stopped ${MAX_CUTS} times` : null;
  }

  /* Whether the first copy went no further for STALL_MS: no table more through, and the database no bigger by STALL_BYTES.
     What it reached at best is written down when it moves on. */
  private stalled(ready: number, size: number): boolean {
    const { best } = this.kept;
    if (!best || ready > best.ready || size >= best.size + STALL_BYTES) {
      this.keep({ best: { ready: Math.max(ready, best?.ready ?? 0), size: Math.max(size, best?.size ?? 0), at: new Date(this.now()).toISOString() } });
      return false;
    }
    return this.now() - Date.parse(best.at) >= STALL_MS;
  }

  /* The leader's slots of tables whose first copy broke off, to name in the report; nothing when there are none. */
  private async leftSlots(sql: Sql, oid: number): Promise<{ left?: string[] }> {
    const { rows } = await sql.query<{ name: string }>(LEFT_SLOTS, [oid]);
    return rows.length ? { left: rows.map(row => row.name) } : {};
  }

  /* How many tables the subscription takes, and how many of them got through their first copy; each look counts
     toward whether the copy moves. */
  private async tables(sql: Sql, oid: number): Promise<{ total: number; ready: number }> {
    const tables = (await this.one<{ total: number; ready: number }>(sql, `SELECT count(*)::int AS total, (count(*) FILTER (WHERE srsubstate = 'r'))::int AS ready FROM pg_subscription_rel WHERE srsubid = $1::oid`, [oid])) ?? { total: 0, ready: 0 };
    this.moves(oid, tables.ready);
    return tables;
  }

  /* A cut of the link stops a subscription whose tables' first copies are under way, as any error of theirs does, and
     the table whose rows were going over starts again from its first row. A table that got through since the last
     look means the copy moves all the same, however often it was stopped: what it was stopped for so far counts no
     more. One that breaks each time it starts gets nothing through, and is given up after ten minutes as before. */
  private moves(oid: number, ready: number): void {
    if (this.through?.oid === oid && ready > this.through.ready) this.disabledSince = null;
    this.through = { oid, ready };
  }

  /* Asked each second for as long as the next copy fills, so on one connection that stays; one that failed is opened
     anew at the next look. */
  private async oldPulse(): Promise<string | null> {
    this.beside ??= this.opts.db(FIRST_DB);
    try {
      return await this.pulse(this.beside);
    } catch (err) {
      const failed = this.beside;
      this.beside = null;
      await failed.close().catch(() => undefined);
      throw err;
    }
  }

  /* Why a copy that follows must be made again, or nothing: its slot is lost on the leader, or the leader has not
     listed it for two views in a row after it did; its subscription stopped and no enabling held; or the leader's
     schema is of another count of migrations than the one this copy was made with. */
  private broken(order: CopyOrder | null, stopped: number): string | null {
    if (order?.slot === 'lost') return SLOT_LOST;
    if (this.kept.missing >= MISSING_VIEWS) return 'the company server no longer lists this copy';
    if (stopped >= ENABLE_FOR_MS) return STOPPED;
    if (order && order.migrations !== null && this.kept.migrations !== null && order.migrations !== this.kept.migrations) return OTHER_VERSION;
    return null;
  }

  /* Count migrations in the actual database. A saved count can describe an earlier copy. */
  private async ownMigrations(sql: Sql): Promise<number | null> {
    const counted = await this.one<{ n: number }>(sql, `SELECT count(*)::int AS n FROM drizzle.__drizzle_migrations`).catch(() => undefined);
    if (counted && counted.n !== this.kept.migrations) this.keep({ migrations: counted.n });
    return counted?.n ?? null;
  }

  /* The leader's count of migrations, when its schema has another than this copy's; null when not. */
  private async otherSchema(sql: Sql, order: CopyOrder | null): Promise<number | null> {
    if (order?.migrations == null) return null;
    const own = await this.ownMigrations(sql);
    return own !== null && own !== order.migrations ? order.migrations : null;
  }

  /* An attempt made with the leader's schema of before ends, and the next asks for the schema now. */
  private schemaChanged(count: number): void {
    if (count === this.kept.updated) return this.giveUp(OTHER_VERSION);
    this.opts.log("This copy was being made with the company server's schema of before the server's update: it is made again with the schema the server has now.");
    this.startOver(count);
  }

  /* An attempt an update of the server ended counts for none: the next begins at once, with the schema the server has
     now. */
  private startOver(updated: number): void {
    this.keep({ attempt: this.kept.attempt + 1, phase: 'drop', notBefore: null, seen: false, missing: 0, cuts: 0, updated });
    this.disabledSince = null;
    this.said = this.making(0);
  }

  /* A copy that follows broke. An update of the server counts for no failed attempt, once for each of its counts of
     migrations. */
  private broke(why: string, order: CopyOrder | null): void {
    const count = why === OTHER_VERSION ? (order?.migrations ?? null) : null;
    const updated = count === this.kept.updated ? null : count;
    if (!this.kept.old) return this.remake(why, updated);
    if (updated === null) return this.giveUp(why);
    this.opts.log("The company server runs another version of the database now: this machine's copy is made again with it. This counts as no failed attempt.");
    this.startOver(updated);
  }

  /* A copy that held every table for an hour, with its changes coming in all along, has not been failing: the attempts
     given up before it count no more. An hour that ends while they stand still clears nothing, or a copy that breaks
     again and again would never be parked. */
  private countStable(sub: Subscription | undefined, stopped: number): void {
    if (!sub || !sub.enabled || stopped > 0) this.haltedAt = this.now();
    if (this.kept.given > 0 && this.kept.readyAt !== null && this.now() - Math.max(Date.parse(this.kept.readyAt), this.haltedAt ?? 0) >= STABLE_MS) this.keep({ given: 0 });
  }

  /* The copy follows. One whose subscription stopped says why, as far as it can tell: no room left, or a change that
     did not fit. One that was made again says which old attempt waits for the leader, and changes places with it once
     the leader has read it. */
  private async ready(sql: Sql, order: CopyOrder | null): Promise<void> {
    /* The server moved in a planned switch, and the new leader made this copy a slot: written down first, then joined. */
    const joining = this.kept.old ? null : this.joinOf(order);
    if (joining) {
      this.disabledSince = null;
      return this.keep({ attempt: joining.attempt, phase: 'join', slot: joining.slot, moved: null, seen: false, missing: 0, ...(order?.leader === undefined ? {} : { leader: order.leader }) });
    }
    const sub = await this.subscription(sql);
    const at = await this.pulse(sql);
    /* A copy a build of before made says now how many migrations its schema has, so a leader of another version makes
       it again and does not start it. */
    if (await this.ownMigrations(sql) === null) {
      this.said = this.making(null, at);
      throw new Error('This copy cannot read its migration journal.');
    }
    /* A view of another leader than the one this copy follows counts toward none of the reasons to make it again,
       until that leader named no slot for it twice in a row: then it did not hold everything, and is made again. */
    const elsewhere = this.moving(order);
    /* A copy that is to be made again whatever its subscription does is not started first: one that stood still for
       the leader's update takes nothing from a database of another version. */
    const known = elsewhere ? null : this.broken(order, 0);
    const stopped = sub && !known ? await this.stoppedFor(sql, sub) : 0;
    this.countStable(sub, stopped);
    const why = elsewhere ? (elsewhere.moved ? MOVED : null) : (known ?? this.broken(order, sub ? stopped : ENABLE_FOR_MS));
    if (why) return this.broke(why, order);
    if (!sub || stopped > 0) {
      const free = this.opts.diskFree();
      this.said = this.stopped(free !== null && free < DISK_FULL ? 'disk_full' : 'apply', at);
      return;
    }
    if (!this.kept.old) {
      this.said = { state: 'ready', progress: null, error: null, at, name: this.name(), old: null };
      return;
    }
    const { led } = this.kept.old;
    this.said = { state: 'ready', progress: null, error: null, at, name: this.name(), old: { attempt: this.kept.old.attempt, ...(led === undefined ? {} : { led }) } };
    await this.startSwap(sql, order, led);
  }

  /* Whether the copy, which follows the leader, holds that the merge of the old database ended, as the leader says it
     did. A leader of a build before says only that it is merged, also of one it merged from a working copy, which stays:
     the leader's own record of that merge, which the copy holds too, says so and under which name, and that is written
     down as if the leader had said it. Until the copy holds that the merge ended, no swap starts. */
  private async mergeHeld(sql: Sql, order: CopyOrder): Promise<boolean> {
    if (order.keepOld !== undefined || this.kept.keepOld !== null) return true;
    const { ended, keep } = mergeEnd(await mergeRecord(sql, this.opts.networkId));
    if (keep) this.keep({ keepOld: keep });
    return ended;
  }

  /* The name the leader's record of the merge, as the new copy holds it, gives the old database to stay under, or null.
     Read on a connection of its own, as the wipe asks while the copy goes on. */
  private async keepHeld(): Promise<string | null> {
    if (!(await this.exists(NEXT_DB))) return null;
    const sql = this.opts.db(NEXT_DB);
    try {
      if (!(await this.one<{ there: boolean }>(sql, "SELECT to_regclass('net.merges') IS NOT NULL AS there"))?.there) return null;
      return mergeEnd(await mergeRecord(sql, this.opts.networkId)).keep;
    } finally {
      await sql.close().catch(() => undefined);
    }
  }

  private saved(): boolean {
    return this.opts.saver?.done() === true;
  }

  /* The old database makes way once the leader merged it: it goes then, unless the leader said to keep it, under the
     name it gave. A name once heard stays its name, though a leader of a build before says only that it is merged. A
     database that led makes way only once its bundle is recorded too. */
  private async startSwap(sql: Sql, order: CopyOrder | null, led: number | undefined): Promise<void> {
    if (!mergedThere(order) || (led !== undefined && !this.saved()) || !(await this.mergeHeld(sql, order!))) return;
    const now = new Date(this.now());
    const keepOld = order!.keepOld ?? this.kept.keepOld ?? undefined;
    this.keep({ swap: 'off', stamp: keepOld ?? stampOf(now), stays: keepOld !== undefined, swapAt: now.toISOString() });
  }

  /* The leader said the old database stays on this machine: that is written down as soon as it is heard, also while the
     machine gives up its copy and takes no step of it. */
  heardKeep(order: CopyOrder | null): void {
    if (order?.keepOld && this.kept.old && this.kept.keepOld !== order.keepOld) this.keep({ keepOld: order.keepOld });
  }

  /* The old databases of the company this machine keeps: those under a name of a moment, and the one the leader said
     stays while it still goes by the name of the copy it was, or that its record of the merge, as the new copy holds it,
     says stays. */
  async keptDatabases(): Promise<string[]> {
    const { rows } = await this.opts.admin.query<{ name: string }>(`SELECT datname AS name FROM pg_database WHERE datname ~ ${literal(OLD_DB_NAME_SQL)} ORDER BY datname`);
    const names = rows.map(row => row.name);
    const { old } = this.kept;
    const keepOld = this.kept.keepOld ?? (old ? await this.keepHeld() : null);
    if (old && keepOld && !names.includes(`hornhoof_old_${keepOld}`) && (await this.exists(FIRST_DB))) names.unshift(FIRST_DB);
    return names;
  }

  /* Every kept hornhoof_old_<stamp> database on this machine with its size, timestamp and why it stayed (#2411). */
  async oldDatabases(): Promise<KeptOldDatabase[]> {
    const { rows } = await this.opts.admin.query<{ name: string }>(`SELECT datname AS name FROM pg_database WHERE datname ~ ${literal(OLD_DB_NAME_SQL)} ORDER BY datname`);
    if (rows.length === 0) return [];
    const upgraded = await this.upgradedStamps();
    const list: KeptOldDatabase[] = [];
    for (const { name } of rows) {
      const entry = await this.describeOldDb(name, upgraded);
      if (entry) list.push(entry);
    }
    return list;
  }

  private async upgradedStamps(): Promise<Set<string>> {
    const stamps = new Set<string>(!this.unparsed && this.kept.keepOld ? [this.kept.keepOld] : []);
    for (const database of [FIRST_DB, NEXT_DB]) {
      await this.collectUpgradedFrom(database, stamps).catch(() => undefined);
    }
    return stamps;
  }

  private async collectUpgradedFrom(database: string, stamps: Set<string>): Promise<void> {
    if (!(await this.exists(database))) return;
    const sql = this.opts.db(database);
    try {
      if (!(await this.one<{ there: boolean }>(sql, "SELECT to_regclass('net.merges') IS NOT NULL AS there"))?.there) return;
      const { rows } = await sql.query<MergeRecord>(MERGE_OF, [this.opts.networkId]);
      for (const row of rows) {
        if (row.keep && KEEP_STAMP.test(row.keep)) stamps.add(row.keep);
      }
    } finally {
      await sql.close().catch(() => undefined);
    }
  }

  private async describeOldDb(name: string, upgraded: ReadonlySet<string>): Promise<KeptOldDatabase | null> {
    const parsed = parseOldStamp(name);
    if (!parsed) return null;
    const sql = this.opts.db(name);
    try {
      const isLed = await this.led(sql);
      if (this.swapDrops(name, isLed)) return null;
      const sized = await this.one<{ size: number }>(sql, 'SELECT pg_database_size(current_database())::float8 AS size');
      const isUpgraded = name === `hornhoof_old_${parsed.stamp}` && upgraded.has(parsed.stamp);
      return { name, bytes: Number(sized?.size ?? 0), createdAt: parsed.createdAt, why: isLed ? 'led' : isUpgraded ? 'upgraded' : 'unmarked' };
    } finally {
      await sql.close().catch(() => undefined);
    }
  }

  /* Each list the leader says is acted on once: it says it again in its next view while the database is still listed.
     While the state file cannot be read, this keeper cannot tell which old database a swap or the leader still holds, so
     it drops none. A drop that fails is said and left for the next list: the copy goes on meanwhile. */
  private async applyDropOld(names: readonly string[] | undefined): Promise<void> {
    if (this.unparsed || !names?.length || names === this.dropsHeard) return;
    this.dropsHeard = names;
    for (const name of names) await this.tryDropOld(name);
  }

  private async tryDropOld(name: string): Promise<void> {
    try {
      await this.dropConfirmedOld(name);
      this.dropsRefused.delete(name);
    } catch (err) {
      if (!this.dropsRefused.has(name)) this.opts.log(`The kept old database ${name} could not be dropped, and the copy goes on: ${reasonOf(err)}`);
      this.dropsRefused.add(name);
    }
  }

  private async dropConfirmedOld(name: string): Promise<void> {
    if (!parseOldStamp(name) || this.isSwappingOld(name) || !(await this.exists(name))) return;
    const sql = this.opts.db(name);
    let ledHere = false;
    try {
      ledHere = await this.led(sql);
      if (!ledHere) await this.dropLocalSubscriptions(sql);
    } finally {
      await sql.close().catch(() => undefined);
    }
    if (ledHere) return;
    await this.opts.admin.query(`SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()`, [name]);
    await this.opts.admin.query(`DROP DATABASE ${ident(name)} WITH (FORCE)`);
    this.opts.log(`Dropped the kept old database ${name} at the owner's confirmed request.`);
  }

  private isSwappingOld(name: string): boolean {
    return !this.unparsed && Boolean(this.kept.swap && this.kept.stamp && name === `hornhoof_old_${this.kept.stamp}`);
  }

  /* The old database of a swap that goes on is no kept one when the swap drops it itself, as dropOld does: unless it
     stays, or it led and no bundle of it is recorded. The card says none of these goes without a person (#2411). */
  private swapDrops(name: string, isLed: boolean): boolean {
    if (!this.isSwappingOld(name) || this.kept.stays || this.kept.keepOld !== null) return false;
    return !isLed || (this.kept.old?.led !== undefined && this.saved());
  }

  private async dropLocalSubscriptions(sql: Sql): Promise<void> {
    for (const sub of await this.subscriptions(sql)) {
      if (sub.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} DISABLE`);
      if (sub.slot) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} SET (slot_name = NONE)`);
      await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} CONNECTION ${literal(NOWHERE)}`);
      await sql.query(`DROP SUBSCRIPTION ${ident(sub.name)}`);
    }
  }

  /* Working copies of merges an app left on this machine when it stopped in the middle of one, as it led: nothing on a
     machine that follows works in one, so they go once its keeper runs. */
  private async sweepMergeCopies(): Promise<void> {
    if (this.swept) return;
    const { rows } = await this.opts.admin.query<{ name: string }>(`SELECT datname AS name FROM pg_database WHERE datname ~ ${literal(MERGE_COPY_NAME)}`);
    for (const { name } of rows) {
      await this.opts.admin.query(`DROP DATABASE IF EXISTS ${ident(name)} WITH (FORCE)`);
      this.opts.log(`Removed ${name}, a working copy a merge of the company server left on this machine.`);
    }
    this.swept = true;
  }

  /* How long the next attempt waits after the ones given up in a row: ten minutes, twice as long after each, two hours at
     most. */
  private wait(): number {
    return Math.min(RETRY_MS * 2 ** this.kept.given, RETRY_MAX_MS);
  }

  /* The attempt that was just given up was the last the copy gets: the count of them in a row, when it is at the limit. */
  private parking(): { since: string; attempts: number; why: 'failed' } | null {
    return this.kept.given + 1 >= MAX_GIVEN ? { since: new Date(this.now()).toISOString(), attempts: this.kept.given + 1, why: 'failed' } : null;
  }

  /* A copy that broke is made again beside the old one: the next attempt, in a database of its own. Written down
     first; the old subscription is parted from its slot on the next ticks, so the leader drops that slot. Unless an
     update of the server broke it, it counts as an attempt given up, so one that breaks again and again waits longer
     each time, and is parked at the limit. The first one that counts waits no time. */
  private remake(why: string, updated: number | null): void {
    const counted = updated === null;
    const parked = counted ? this.parking() : null;
    this.opts.log(`This machine's copy is made again: ${why}. The old one is read until the new one is whole.`);
    const wait = counted && this.kept.given > 0 ? this.wait() : 0;
    this.keep({
      old: { attempt: this.kept.attempt, migrations: this.kept.migrations }, attempt: this.kept.attempt + 1, database: NEXT_DB, phase: 'detach', migrations: null,
      notBefore: wait === 0 || parked ? null : new Date(this.now() + wait).toISOString(), seen: false, missing: 0, given: this.kept.given + Number(counted), cuts: 0, best: null, readyAt: null, parked, updated: updated ?? this.kept.updated,
    });
    this.disabledSince = null;
    this.said = parked ? this.parkedReport() : this.making(null);
    if (parked) this.parkLine(parked.attempts);
  }

  /* An attempt is given up whole before the next begins, and why is said: the next number and the phase are written down
     first, so a keeper that starts in the middle goes on with what is left. The next asks for its schema ten minutes
     later, twice as long after each attempt given up in a row, two hours at most. At the limit the copy is parked, with
     its slots dropped as any given up. */
  private giveUp(why: string): void {
    const parked = this.parking();
    this.opts.log(`This attempt at the copy of the company's database is given up: ${why}.`);
    this.keep({ attempt: this.kept.attempt + 1, phase: 'drop', notBefore: parked ? null : new Date(this.now() + this.wait()).toISOString(), seen: false, missing: 0, given: this.kept.given + 1, cuts: 0, parked });
    this.disabledSince = null;
    if (parked) this.parkLine(parked.attempts);
    this.said = parked ? this.parkedReport() : this.making(0);
  }

  /* The leader measured the path to this machine as too weak for a copy that is not whole: what it made is dropped with its
     slots as an attempt given up, and nothing is made while the path stays so. It counts for no attempt given up. */
  private parkWeak(why: 'slow' | 'late'): void {
    this.opts.log(
      why === 'slow'
        ? "The path from the company server to this machine is measured too slow for a copy of the company's database, so none is made over it. What was made is dropped, with its slots on the company server."
        : "The path from the company server to this machine answers too late for a copy of the company's database, so none is made over it. What was made is dropped, with its slots on the company server.",
    );
    this.keep({ attempt: this.kept.attempt + 1, phase: 'drop', notBefore: null, seen: false, missing: 0, cuts: 0, best: null, parked: { since: new Date(this.now()).toISOString(), attempts: Math.max(1, this.kept.given), why } });
    this.disabledSince = null;
    this.said = this.parkedReport();
  }

  private parkLine(attempts: number): void {
    this.opts.log(
      `This machine's copy of the company's database could not be made in ${attempts} attempts in a row, so this machine gives up this copy for now. It tries again by itself in ${parkedFor(attempts) / 3_600_000} h, or at once when the CEO asks. What it held on the company server is dropped.`,
    );
  }

  /* A copy that was given up makes nothing until it is tried again: then the attempt begins in the empty database that
     was made for it. When the CEO asks for it by hand, the count of attempts given up in a row starts over. */
  private parked(order: CopyOrder | null): void {
    const again = this.again(order);
    if (!again) {
      this.said = this.parkedReport();
      return;
    }
    this.opts.log(again);
    this.keep({ phase: 'schema', parked: null, given: order?.retry ? 0 : this.kept.given, cuts: 0, best: null, readyAt: null, notBefore: null, schema: null, seen: false, missing: 0 });
    this.disabledSince = null;
    this.said = this.making(0);
  }

  /* Why a copy that was given up is tried again now, or nothing: never without a word of the leader's; when the CEO asks;
     else by itself, over no path the leader measures weak: one given up for its path once the path carries a copy, and
     one given up for failing once its pause is over. */
  private again(order: CopyOrder | null): string | null {
    if (!order) return null;
    if (order.retry) return "The CEO asked for this machine's copy of the company's database again: it is made anew.";
    if (order.weak !== undefined) return null;
    const { parked } = this.kept;
    if (parked?.why !== 'failed') return 'The path from the company server to this machine carries a copy now: it is made.';
    return this.now() - Date.parse(parked.since) >= parkedFor(parked.attempts) ? "This machine's copy of the company's database is tried again, after the pause since it was given up." : null;
  }

  /* What a parked copy says: stopped, and the old database that still waits to be merged. */
  private parkedReport(): CopyReport {
    const { old, parked } = this.kept;
    return {
      state: 'stopped', progress: null, error: 'apply', at: null, name: this.name(), old: old ? { attempt: old.attempt, ...(old.led === undefined ? {} : { led: old.led }) } : null,
      ...(parked ? { gaveUp: parked } : {}),
    };
  }

  /* Each subscription of a database is given up: disabled, parted from its slot, which the leader then drops, and
     dropped. Each step is skipped when it is done. One that is dropped goes with its slot where the leader answers in
     time: Postgres then drops on the leader that slot and those of its tables' first copies that are not through,
     which would else stay there until the leader's sweep, and reserve its log meanwhile. Otherwise it is parted from
     its slot and from the leader itself, so its drop asks the leader nothing more and leaves those to the sweep. */
  private async release(sql: Sql, drop: boolean): Promise<void> {
    for (const sub of await this.subscriptions(sql)) {
      if (sub.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} DISABLE`);
      if (drop && sub.slot) {
        try {
          await this.askingLeader(sql, `DROP SUBSCRIPTION ${ident(sub.name)}`);
          continue;
        } catch (err) {
          this.opts.log(`Could not drop the slots of a copy given up on the company server, which drops them itself later: ${reasonOf(err)}`);
        }
      }
      if (sub.slot) await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} SET (slot_name = NONE)`);
      if (!drop) continue;
      await sql.query(`ALTER SUBSCRIPTION ${ident(sub.name)} CONNECTION ${literal(NOWHERE)}`);
      await sql.query(`DROP SUBSCRIPTION ${ident(sub.name)}`);
    }
  }

  /* A statement of the copy's Postgres that asks the leader something on the way. Postgres waits for the leader's
     answer for as long as the link holds the connection open with none, whatever the connection's own timeout says,
     and goes on after the keeper stopped waiting: the next tick would then pile the same statement onto it, each
     holding its locks, until the link let go of them all at once. So the statement's own session ends the wait first. */
  private async askingLeader(sql: Sql, text: string): Promise<void> {
    await sql.query(`SET statement_timeout = ${LEADER_WAIT_MS}`);
    try {
      await sql.query(text);
    } finally {
      await sql.query('RESET statement_timeout').catch(() => undefined);
    }
  }

  /* The old copy stops following: its subscription is disabled and parted from its slot, and stays, with its database,
     until the leader has read that one. Then the side database is made, empty. */
  private async detach(): Promise<void> {
    await this.release(this.on(FIRST_DB), false);
    this.keep({ phase: 'drop' });
  }

  private async databaseMark(database: string): Promise<string | null> {
    const row = await this.one<{ mark: string | null }>(
      this.opts.admin,
      `SELECT pg_catalog.shobj_description(oid, 'pg_database') AS mark FROM pg_database WHERE datname = $1`,
      [database],
    );
    return row?.mark ?? null;
  }

  private async createMarkedDb(database: string): Promise<void> {
    await this.opts.admin.query(`CREATE DATABASE ${ident(database)}`);
    await this.markOwn(database);
  }

  /* A database this keeper makes, or takes empty, carries the attempt's name as its mark, written down with it. */
  private async markOwn(database: string): Promise<void> {
    const mark = this.name();
    await this.opts.admin.query(`COMMENT ON DATABASE ${ident(database)} IS ${literal(mark)}`);
    this.keep({ made: [...this.kept.made, mark].slice(-MADE_MAX) });
  }

  /* Whether the database carries a mark this keeper wrote down as it made it. */
  private async madeHere(database: string): Promise<boolean> {
    const mark = await this.databaseMark(database);
    return mark !== null && this.kept.made.includes(mark);
  }

  private async oldSlotName(): Promise<string> {
    const base = `hornhoof_old_${stampOf(new Date(this.now()))}`;
    return (await this.exists(base)) ? `${base}_${this.kept.attempt}` : base;
  }

  /* A database this keeper did not make is never dropped: it is parted from its subscriptions, which stay, and kept under
     another name, for a person to see and decide on. */
  private async preserveDb(database: string, sql: Sql): Promise<void> {
    await this.release(sql, false);
    await this.close();
    const old = await this.oldSlotName();
    await this.opts.admin.query(`SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()`, [database]);
    await this.opts.admin.query(`ALTER DATABASE ${ident(database)} RENAME TO ${ident(old)}`);
    this.opts.log(`The database ${database} carries no mark this keeper made it with, so it is kept as ${old} instead of being dropped.`);
  }

  private async clearDroppedDb(database: string, sql: Sql): Promise<void> {
    if (!(await this.madeHere(database))) return this.preserveDb(database, sql);
    await this.release(sql, true);
    await this.close();
    await this.opts.admin.query(`DROP DATABASE ${ident(database)} WITH (FORCE)`);
  }

  /* The database of an attempt that was given up goes, with its subscriptions, and is made anew and empty. Never one
     that once led the company, and only one that carries a mark this keeper made it with. */
  private async drop(): Promise<void> {
    const { database } = this.kept;
    this.said = this.kept.parked ? this.parkedReport() : this.making(0, this.said.at);
    if (await this.exists(database)) {
      const sql = this.on(database);
      if (await this.led(sql)) {
        this.said = this.stopped('led');
        return;
      }
      await this.clearDroppedDb(database, sql);
    }
    await this.createMarkedDb(database);
    this.keep({ phase: this.kept.parked ? 'parked' : 'schema', migrations: null });
  }

  /* The copy that was made again takes the place of the old one. Each step is written down before it runs, and each
     finds out for itself whether its work is done, so a keeper that starts in the middle goes on from there. */
  private async swap(): Promise<void> {
    const step = this.kept.swap!;
    const old = `hornhoof_old_${this.kept.stamp!}`;
    const { admin } = this.opts;
    if (step === 'off') {
      if (this.now() - Date.parse(this.kept.swapAt!) >= OFF_FOR_MS) this.keep({ swap: 'disable' });
      return;
    }
    if (step === 'disable') {
      if (await this.exists(NEXT_DB)) {
        const sql = this.on(NEXT_DB);
        if ((await this.subscription(sql))?.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(this.name())} DISABLE`);
      }
      return this.keep({ swap: 'rename' });
    }
    if (step === 'rename') {
      await this.close();
      await admin.query(`SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = ANY($1::text[]) AND pid <> pg_backend_pid()`, [[FIRST_DB, NEXT_DB]]);
      if ((await this.exists(NEXT_DB)) && (await this.exists(FIRST_DB)) && !(await this.exists(old))) await admin.query(`ALTER DATABASE ${ident(FIRST_DB)} RENAME TO ${ident(old)}`);
      if ((await this.exists(NEXT_DB)) && !(await this.exists(FIRST_DB))) await admin.query(`ALTER DATABASE ${ident(NEXT_DB)} RENAME TO ${ident(FIRST_DB)}`);
      return this.keep({ swap: 'enable', database: FIRST_DB });
    }
    if (step === 'enable') {
      const sql = this.on(FIRST_DB);
      const sub = await this.subscription(sql);
      if (sub && !sub.enabled) await sql.query(`ALTER SUBSCRIPTION ${ident(this.name())} ENABLE`);
      return this.keep({ swap: 'drop_sub' });
    }
    if (step === 'drop_sub') {
      if (await this.exists(old)) await this.release(this.on(old), true);
      return this.keep({ swap: 'drop_db' });
    }
    if (step === 'drop_db') return this.dropOld(old);
    /* The role's rights are per database, so they are made in full on the one that is read now. */
    await ensureReplica(() => this.opts.db(FIRST_DB), this.opts.password);
    if (this.kept.old?.led !== undefined) this.opts.saver?.forget();
    this.keep({ swap: null, stamp: null, stays: false, keepOld: null, swapAt: null, old: null, database: FIRST_DB, phase: 'ready', readyAt: new Date(this.now()).toISOString(), cuts: 0 });
  }

  /* The old database goes, once the new copy took its place, unless it is one that stays, as the leader may say only
     while its swap goes on. */
  private async dropOld(old: string): Promise<void> {
    if (this.kept.stays || this.kept.keepOld !== null) {
      /* No connection of this keeper's stands in the way of whoever removes it later. */
      await this.close();
      this.opts.log(`This machine's old database of the company stays here as ${old}: the company server merged it after bringing it up to its own schema, and nothing removes it without a person.`);
    } else if (await this.exists(old)) {
      /* A database that led goes only as the old one of a remake whose bundle is recorded and whose merge the leader
         made; any other that once led the company stays, and the copy says so. */
      const saved = this.kept.old?.led !== undefined && this.saved();
      if (!saved && (await this.led(this.on(old)))) {
        this.said = this.stopped('led', this.said.at);
        return;
      }
      await this.close();
      await this.opts.admin.query(`DROP DATABASE ${ident(old)} WITH (FORCE)`);
    }
    this.keep({ swap: 'read' });
  }
}
