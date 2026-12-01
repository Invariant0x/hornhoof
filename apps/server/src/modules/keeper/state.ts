import { chmodSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { z } from 'zod';
import { QuestionShape } from './question.js';

export const KEEPER_FILE = 'keeper.json';
export const FRESH_MS = 10_000;

export const MODES = ['lead', 'read', 'maintenance', 'off'] as const;
export type Mode = (typeof MODES)[number];
/* Why the keeper keeps the app off on purpose, for as long as it says off: leaving, the machine gives what it held of
   the company's data to the leader and then is wiped. An off that says none is one the app has yet to come out of. */
export const OFF_REASONS = ['leaving'] as const;
export type OffReason = (typeof OFF_REASONS)[number];

/* Why the leader could not load what a machine gave back, in a word of its own for each line its updater gives: a column
   the leader's schema has none of, rows its table did not take, what is not the company's tables, or the leader itself. */
export const UPLOAD_FAILS = ['schema', 'rows', 'content', 'server', 'other'] as const;
export type UploadFail = (typeof UPLOAD_FAILS)[number];

const KeeperStateShape = z.object({
  mode: z.enum(MODES),
  /* With off only: why it is meant to stay off. */
  off: z.enum(OFF_REASONS).optional(),
  at: z.string(),
  link: z.object({ host: z.string().nullable(), fingerprint256: z.string().nullable() }).nullable(),
  /* The doors the keeper holds open to other machines' databases: the port of each, by the machine's network id. */
  doors: z.record(z.string(), z.number().int().min(1).max(65535)).optional(),
  /* How each copy does, as the keeper that leads reads it from its own Postgres, by the copy's name. */
  copies: z.array(z.object({ name: z.string(), state: z.enum(['sync', 'pace', 'behind', 'silent']) })).optional(),
  /* How fast the keeper that leads sent to each machine at its best in the last week, in Mbit/s, by the machine's id. */
  throughput: z.record(z.string(), z.object({ mbps: z.number().int().min(0), at: z.string() })).optional(),
  /* The uploads the keeper that leads could not load on the build it runs: whose, by the machine's network id, why, and
     since when. It takes none of them again until it runs another build. */
  uploads: z.array(z.object({ machine: z.string(), why: z.enum(UPLOAD_FAILS).catch('other'), since: z.string() })).optional().catch(undefined),
  /* Whether this machine reaches hornhoof.org, as its keeper last saw it; true when left out. A machine that only
     reads and does not is cut off, and its agents are told to wrap up. */
  internet: z.boolean().optional(),
  /* The question a copy puts to the CEO while the machine that leads is gone and the copy may lack changes. */
  question: QuestionShape.nullable().optional(),
  /* Said with read: no other machine can lead before this one takes its next term, which it may do in moments, so its
     app keeps its sockets for that short way back. Left out, as while the server goes to another machine, the app lets
     them go as it leaves lead: else a person's terminal would act through a machine whose database another leads past. */
  rejoin: z.boolean().optional(),
});
export type KeeperState = z.infer<typeof KeeperStateShape>;

/* The keeper's last word, or null when the file is missing, cut short or not this shape: the app then keeps what it has. */
export function readKeeperState(dir: string): KeeperState | null {
  try {
    const parsed = KeeperStateShape.safeParse(JSON.parse(readFileSync(join(dir, KEEPER_FILE), 'utf8')));
    return parsed.success ? parsed.data : null;
  } catch {
    return null;
  }
}

/* Written whole and then renamed, so the app never reads half a word. The file holds no key and no token, so any
   reader may have it. */
export function writeKeeperState(dir: string, state: KeeperState): void {
  const path = join(dir, KEEPER_FILE);
  const partial = `${path}.${process.pid}.tmp`;
  writeFileSync(partial, JSON.stringify(state));
  chmodSync(partial, 0o644);
  renameSync(partial, path);
}

/* The word, only while it is recent: a keeper that stopped writing is not obeyed. A word from the future means the clock
   stepped back, so it says nothing about whether the keeper still lives; a live keeper's next word is obeyed anyway. */
export function freshState(dir: string, now: number, staleMs = FRESH_MS): KeeperState | null {
  const state = readKeeperState(dir);
  if (!state) return null;
  const age = now - Date.parse(state.at);
  return age >= 0 && age <= staleMs ? state : null;
}
