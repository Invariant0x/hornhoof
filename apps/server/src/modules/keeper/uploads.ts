import { createWriteStream, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync } from 'node:fs';
import { join } from 'node:path';
import type { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import type { Peer } from '../../net/peer-server.js';
import { stampOf } from './copy.js';
import { reasonOf, writePrivately } from './machine-keys.js';
import type { UploadFail } from './state.js';

/* In the control folder of the machine that uploads: what its keeper asks its updater for, { id }. */
export const UPLOAD_FILE = 'upload.json';
/* In the control folder of the leader: what its keeper asks its updater to load, { id, machine, file, database,
   unpackMax }. The updater removes it once the load ended, and says how beside the upload's place: <file's name
   without .tar.gz>.done or .failed. */
export const LOAD_FILE = 'load.json';
export const UPLOADS_DIR = 'uploads';
const PACKED = '.tar.gz';
/* Beside an upload's place on the leader: the build of the app whose keeper took it. A load that failed is tried again
   only by another build, which may load what this one could not. */
const TAKEN = '.taken';
const FAILED = '.failed';

/* The word for each line the leader's updater gives for a load that failed (apps/updater/lib/handoff.sh), so the machine
   and the CEO's card say why in words of their own; the line itself goes to the log. */
const FAILS = new Map<string, UploadFail>([
  ['The folder to unpack the upload in could not be made.', 'server'],
  ['The upload unpacks to more than it may.', 'content'],
  ['The upload cannot be read.', 'content'],
  ['The upload holds a file that is no table of the company.', 'content'],
  ['The upload holds a table twice.', 'content'],
  ['The upload holds what is no file.', 'content'],
  ['The upload holds a table this server has none of.', 'schema'],
  ['A file of the upload names a column its table has none of.', 'schema'],
  ['A table of the upload could not be loaded.', 'rows'],
  ['The database for the upload could not be made.', 'server'],
  ["This server's schema could not be loaded into the database for the upload.", 'server'],
  ['The database for the upload could not be asked.', 'server'],
  ['The database of the upload could not be given its name.', 'server'],
  ['The request names no database of an upload.', 'server'],
]);
/* What an upload may be larger by than the leader's own database, three times over, and four unpacked. */
export const UPLOAD_SPARE = 2 ** 30;
/* A machine offers its upload again until the leader's view says it has it: this long after the leader took it, as a
   load that failed there leaves it wanted again, or said it could not load it on the build it runs, and each minute
   after any other answer. */
export const RETRY_UPLOAD_MS = 600_000;
export const UPLOAD_AGAIN_MS = 60_000;
/* In the control folder of the machine that leaves: what its keeper asks its updater to wipe, { id, step? }, and the
   updater's word that it is done, { id, at }. */
export const WIPE_FILE = 'wipe.json';
export const WIPED_FILE = 'wiped.json';

/* A machine that owes an upload, as the app names it: the row of the machine, its id in the network, and how large its
   upload may be, packed and unpacked. */
export type UploadAllowed = { machine: string; networkId: string; max: number; unpackMax: number };
/* What a machine that offers its upload is answered: taken, or why not; 422 with why, for one whose load failed here. */
export type UploadAnswer = { status: 201 | 400 | 403 | 409 | 413 | 422; why?: UploadFail };
export type PeerUploads = { put(peer: Peer, id: string, body: Readable, length: number | null): Promise<UploadAnswer> };
/* An upload the leader could not load on the build it runs, for its keeper's word to the app: the machine's network id. */
export type FailedUpload = { machine: string; why: UploadFail; since: string };


/* The chunks as they come, counted, until more than max came: then the upload is refused as larger than it may be. */
function capped(max: number, count: { size: number; tooLarge: boolean }): (chunks: AsyncIterable<Buffer>) => AsyncGenerator<Buffer> {
  return async function* (chunks: AsyncIterable<Buffer>) {
    for await (const chunk of chunks) {
      count.size += chunk.length;
      if (count.size > max) {
        count.tooLarge = true;
        throw new Error('the upload is larger than it may be');
      }
      yield chunk;
    }
  };
}

/* Takes what a machine held when it stopped holding the company's data: only from a machine the app says owes it, one
   at a time, up to the size the app allows and only whole, into a folder only the keeper and the updater read. Nothing
   of it is read here: the updater loads it, as data alone, into a database of its own, and the leader's merge reads
   that. A machine offers the same upload until the leader says it has it: one that was loaded is answered as taken and
   not taken twice. One whose load failed is refused, with why, until another build takes it once more: what failed to
   load here fails again here, and each time costs the machine the upload and the leader its disk. */
export class UploadTaker {
  /* An upload is being written now. */
  private taking = false;
  /* The uploads whose refusal went to the log already. */
  private readonly said = new Set<string>();

  /* build: the app's build, its commit. */
  constructor(private readonly opts: { controlDir: string; build: string; allowed: () => UploadAllowed[]; log: (line: string) => void; now?: () => Date }) {}

  private dir(): string {
    return join(this.opts.controlDir, UPLOADS_DIR);
  }

  /* What a keeper that stopped in the middle of an upload left is no upload, and neither is one it took and asked no
     load of, and nor is the build that took it. */
  start(): void {
    const loading = existsSync(join(this.opts.controlDir, LOAD_FILE));
    try {
      for (const name of existsSync(this.dir()) ? readdirSync(this.dir()) : []) {
        if (name.endsWith('.part')) rmSync(join(this.dir(), name), { force: true });
        if (!loading && name.endsWith(PACKED)) {
          rmSync(join(this.dir(), name), { force: true });
          rmSync(join(this.dir(), `${name.slice(0, -PACKED.length)}${TAKEN}`), { force: true });
        }
      }
    } catch (err) {
      this.opts.log(`Could not clear what an upload left half done: ${reasonOf(err)}`);
    }
  }

  /* What the updater said of the uploads of machines that owe none any more is of no use. */
  private forget(allowed: UploadAllowed[]): void {
    for (const name of existsSync(this.dir()) ? readdirSync(this.dir()) : []) {
      if ((name.endsWith('.done') || name.endsWith(FAILED) || name.endsWith(TAKEN)) && !allowed.some(one => name.startsWith(`${one.networkId}-`))) rmSync(join(this.dir(), name), { force: true });
    }
  }

  /* The load of the upload at this place failed on this build: why, the updater's line, and since when. */
  private failedHere(place: string): { why: UploadFail; line: string; since: string } | null {
    try {
      if (readFileSync(`${place}${TAKEN}`, 'utf8') !== this.opts.build) return null;
      const line = readFileSync(`${place}${FAILED}`, 'utf8').split('\n')[0]!.trim().slice(0, 300);
      return { why: FAILS.get(line) ?? 'other', line, since: statSync(`${place}${FAILED}`).mtime.toISOString() };
    } catch {
      return null;
    }
  }

  /* The uploads of the machines that still owe one whose load failed on this build; none while the folder cannot be
     read, so the keeper's word to its app is never held up by it. */
  failed(): FailedUpload[] {
    const allowed = this.opts.allowed();
    let names: string[] = [];
    try {
      names = existsSync(this.dir()) ? readdirSync(this.dir()) : [];
    } catch {
      return [];
    }
    return names.flatMap(name => {
      const owner = name.endsWith(FAILED) ? allowed.find(one => name.startsWith(`${one.networkId}-`)) : undefined;
      const failed = owner ? this.failedHere(join(this.dir(), name.slice(0, -FAILED.length))) : null;
      return owner && failed ? [{ machine: owner.networkId, why: failed.why, since: failed.since }] : [];
    });
  }

  peer(): PeerUploads {
    return { put: (peer, id, body, length) => this.put(peer, id, body, length) };
  }

  private async put(peer: Peer, id: string, body: Readable, length: number | null): Promise<UploadAnswer> {
    const all = this.opts.allowed();
    const allowed = all.find(one => one.machine === peer.machine);
    if (!allowed) return { status: 403 };
    this.forget(all);
    const place = join(this.dir(), `${allowed.networkId}-${id}`);
    const settled = this.settled(allowed, place);
    if (settled) return settled;
    if (length === null) return { status: 400 };
    if (length > allowed.max) return { status: 413 };
    /* One at a time, until the updater took the load's request away. */
    if (this.taking || existsSync(join(this.opts.controlDir, LOAD_FILE))) return { status: 409 };
    /* Taken before the first byte is read, so a second machine never writes beside the first. */
    this.taking = true;
    return this.take(allowed, id, place, body, length);
  }

  /* Loaded already: the app says so to the machine within the minute. Its load failed on this build: refused before a
     byte is read. Neither: null. */
  private settled(allowed: UploadAllowed, place: string): UploadAnswer | null {
    if (existsSync(`${place}.done`)) return { status: 201 };
    const failed = this.failedHere(place);
    if (!failed) return null;
    if (!this.said.has(place)) this.opts.log(`The upload of machine ${allowed.machine} is not taken again, as its load failed on this build: ${failed.line}`);
    this.said.add(place);
    return { status: 422, why: failed.why };
  }

  /* The upload written whole beside where it goes, then moved there, and the updater asked to load it. */
  private async take(allowed: UploadAllowed, id: string, place: string, body: Readable, length: number): Promise<UploadAnswer> {
    const file = `${place}${PACKED}`;
    const part = `${file}.part`;
    const count = { size: 0, tooLarge: false };
    try {
      mkdirSync(this.dir(), { recursive: true, mode: 0o700 });
      rmSync(`${place}${FAILED}`, { force: true });
      rmSync(`${place}${TAKEN}`, { force: true });
      await pipeline(body, capped(allowed.max, count), createWriteStream(part, { mode: 0o600 }));
      /* A peer that left in the middle ends the stream as one that sent everything does. */
      if (count.size !== length) throw new Error('the upload was cut');
      renameSync(part, file);
      writePrivately(`${place}${TAKEN}`, this.opts.build);
      this.askLoad(allowed, id, file);
      return { status: 201 };
    } catch {
      rmSync(part, { force: true });
      return { status: count.tooLarge ? 413 : 400 };
    } finally {
      this.taking = false;
    }
  }

  private askLoad(allowed: UploadAllowed, id: string, file: string): void {
    const database = `hornhoof_upload_${allowed.networkId.slice(0, 16).toLowerCase()}_${stampOf(this.opts.now?.() ?? new Date())}`;
    writePrivately(join(this.opts.controlDir, LOAD_FILE), JSON.stringify({ id, machine: allowed.machine, file, database, unpackMax: allowed.unpackMax }));
  }
}
