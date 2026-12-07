import { randomUUID } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { join } from 'node:path';
import type { Readable } from 'node:stream';
import { z } from 'zod';
import { COPY_STATE, type UploadWhy } from './copy.js';
import { reasonOf, writePrivately } from './machine-keys.js';
import { UPLOAD_FAILS, type UploadFail } from './state.js';
import { RETRY_UPLOAD_MS, UPLOAD_AGAIN_MS, UPLOAD_FILE, UPLOADS_DIR, WIPE_FILE, WIPED_FILE } from './uploads.js';

const PACKED = '.tar.gz';
/* What the keeper says as its copy stops, by why the leader says the machine gives up the data; with no reason given,
   as by a leader of a build before, it claims none. */
const STOPS = 'its copy stops, and what it holds goes to the company server.';
const STOPPED: Record<UploadWhy | 'none', string> = {
  scope: `This machine's owner does not see the whole company any more: ${STOPS}`,
  ranked: `The company's other machines keep its copies now, so this machine keeps none any more: ${STOPS}`,
  none: `This machine holds the company's data no more: ${STOPS}`,
};
/* Why the leader could not load what this machine held, as the keeper says it. */
const UNLOADED: Record<UploadFail, string> = {
  schema: "its tables have a column the company server's tables have no more, as they are of an older version",
  rows: "the rows of one of its tables did not go into the company server's table",
  content: "what it sent cannot be read as the company's tables",
  server: 'the company server could not make a database for it',
  other: 'its load failed',
};
const UnloadedShape = z.object({ why: z.enum(UPLOAD_FAILS) });

/* Why the leader says it could not load the upload, from the little it answers; a word it does not know is a load that
   failed, and claims no reason. */
async function unloadedWhy(body: Readable | undefined): Promise<UploadFail> {
  if (!body) return 'other';
  let text = '';
  try {
    for await (const chunk of body) {
      text += String(chunk);
      if (text.length > 1024) return 'other';
    }
    const said = UnloadedShape.safeParse(JSON.parse(text));
    return said.success ? said.data.why : 'other';
  } catch {
    return 'other';
  } finally {
    body.destroy();
  }
}

/* The company server's schema as the leader says it: the count of its migrations, and the digest of the build it runs,
   whose migrations they are, or none while it names no build. The updater packs what this machine holds at that schema,
   in a working copy brought there by this build's migrations, and only on that build (#2277); the upload's answer says
   which schema it was made at. */
export type LeaderSchema = { migrations: number; digest: string | null };
const schemaWord = (schema: LeaderSchema): string => `${schema.migrations} ${schema.digest}`;

/* The upload the updater made, by its id: the one whose answer it gave beside its packed file. */
function madeIn(names: string[]): string | undefined {
  const done = names.find(name => name.endsWith('.done') && names.includes(`${name.slice(0, -'.done'.length)}${PACKED}`));
  return done?.slice(0, -'.done'.length);
}

/* What the keeper's own folder holds of the time this machine kept a copy: how far its copy was, and the settings of
   the clients that reached the other data machines and offered this one to them. */
const KEEPER_FILES = [COPY_STATE, 'frpc-peer.toml', 'frpc-visit.toml'];

export type LeavingOptions = {
  controlDir: string;
  /* The keeper's own folder. */
  dir: string;
  /* Stops this machine's copy from taking anything more from the leader. */
  halt: () => Promise<void>;
  /* The old databases of the company this machine keeps, which only a person removes. */
  kept: () => Promise<string[]>;
  /* Sends one packed upload to the keeper that leads, and gives its answer: the status, and the body to read or leave. */
  put: (id: string, file: string, length: number) => Promise<{ status: number; body?: Readable }>;
  /* The address of the company's link, https and its host; null without one. A machine the company was installed on
     reaches the company there once it is wiped, as a worker. */
  server?: () => string | null;
  log: (line: string) => void;
  clock?: () => number;
  /* How long after the leader took an upload, or could not load it, it is offered again, and how long after anything else. */
  againMs?: number;
  retryMs?: number;
};

/* What the keeper of a machine does once it may hold the company's data no longer, as its owner sees the whole company
   no more or the ranking gave its copy to other machines: it stops its copy, asks its updater for everything the copy
   holds and gives that to the leader, and only when the leader says it has that merged and saved asks its updater to
   wipe the machine. Until then nothing the machine holds is removed, and none of it while it keeps an old database only
   a person removes. */
export class Leaving {
  private halted = false;
  private readonly said = new Set<string>();
  /* The last time an upload was offered to the leader, and what it answered; null while none was. */
  private offered: { id: string; at: number; status: number | null } | null = null;
  /* Since when the updater's word that it could not make the upload was seen. */
  private failedAt: number | null = null;
  /* The uploads the leader could not load for their schema. */
  private readonly unloaded = new Set<string>();
  /* The schema an upload that said none was last made again at. */
  private remadeAt: string | null = null;

  constructor(private readonly opts: LeavingOptions) {}

  private clock(): number {
    return this.opts.clock?.() ?? performance.now();
  }

  private sayOnce(what: string, line: string): void {
    if (this.said.has(what)) return;
    this.said.add(what);
    this.opts.log(line);
  }

  /* One step, by what the leader says this machine still owes: what it holds, nothing while the leader reads that, or
     its wipe; and why, and the schema it is at, as the leader says them. */
  async step(owed: 'waiting' | 'received' | 'wipe', why?: UploadWhy, schema: LeaderSchema | null = null): Promise<void> {
    if (!(await this.halt(why))) return;
    if (owed === 'waiting') return this.give(schema);
    this.dropUpload();
    if (owed === 'wipe') await this.askWipe();
  }

  /* Nothing is read from a copy that still changes. */
  private async halt(why: UploadWhy | undefined): Promise<boolean> {
    if (this.halted) return true;
    try {
      await this.opts.halt();
      this.halted = true;
      this.opts.log(STOPPED[why ?? 'none']);
    } catch (err) {
      this.sayOnce('halt', `Could not stop this machine's copy yet: ${reasonOf(err)}`);
    }
    return this.halted;
  }

  private uploads(): string {
    return join(this.opts.controlDir, UPLOADS_DIR);
  }

  private names(): string[] {
    return existsSync(this.uploads()) ? readdirSync(this.uploads()) : [];
  }

  /* The upload the updater made is offered to the leader; with none, the updater is asked for one. One made at a schema
     the leader has no more is made again, once the leader names its build: one made at another than the leader says now,
     or one that says none, as an updater of before made it, that the leader could not load for its schema. */
  private async give(schema: LeaderSchema | null): Promise<void> {
    const names = this.names();
    const made = madeIn(names);
    if (made === undefined) return this.askOnce(names, schema);
    /* One made at a schema a leader confirmed goes only to a leader that confirms its own: the word of a leader before, or
       of a view that names no build, is none of the one that leads now (head's rule, 01.12). */
    if (this.madeAt(made) && !schema?.digest) {
      return this.sayOnce('unconfirmed', 'The company server in reach has not confirmed its schema: this machine offers what it packed once it does.');
    }
    if (!this.madeElsewhere(made, schema)) return this.offer(made);
    this.ask(names, schema);
  }

  /* The schema the updater says it made the upload at: none for an updater of before, null when its answer is not read. */
  private madeAt(id: string): string | null {
    try {
      return readFileSync(join(this.uploads(), `${id}.done`), 'utf8').trim();
    } catch {
      return null;
    }
  }

  /* With no upload made, the updater is asked for one, unless it works on one. One it could not make is asked for again
     a minute later. */
  private askOnce(names: string[], schema: LeaderSchema | null): void {
    if (existsSync(join(this.opts.controlDir, UPLOAD_FILE))) return;
    if (names.some(name => name.endsWith('.failed'))) {
      this.failedAt ??= this.clock();
      if (this.clock() - this.failedAt < (this.opts.retryMs ?? UPLOAD_AGAIN_MS)) return;
    }
    this.ask(names, schema);
  }

  /* The updater is asked for what this machine holds at the leader's schema, once the leader says it, in place of what
     it made before. */
  private ask(names: string[], schema: LeaderSchema | null): void {
    if (!schema) return this.sayOnce('schema', "The company server has not said its schema yet: this machine packs what it holds once it does.");
    this.failedAt = null;
    try {
      for (const name of names) rmSync(join(this.uploads(), name), { recursive: true, force: true });
      writePrivately(join(this.opts.controlDir, UPLOAD_FILE), JSON.stringify({ id: randomUUID(), ...schema }));
    } catch (err) {
      this.sayOnce('ask', `Could not ask the updater for what this machine holds: ${reasonOf(err)}`);
    }
  }

  /* Whether the upload was made at a schema the leader has no more, by what the updater's answer says of it. */
  private madeElsewhere(id: string, schema: LeaderSchema | null): boolean {
    if (!schema?.digest) return false;
    const said = this.madeAt(id);
    if (said === null) return false;
    if (said !== '') return said !== schemaWord(schema);
    return this.unloaded.has(id) && this.remakeOnce(schemaWord(schema));
  }

  /* An upload that says no schema is made again once at each schema the leader confirms: an updater of before, that
     packs at none, makes the same again, and the machine then waits for that updater's update, packing nothing more. */
  private remakeOnce(word: string): boolean {
    if (this.remadeAt !== word) {
      this.remadeAt = word;
      return true;
    }
    this.sayOnce(`no schema ${word}`, "This machine's updater packs nothing at the company server's schema yet: it waits for its update before it packs what this machine holds again.");
    return false;
  }

  /* The same upload is offered until the leader's view says it has it: a leader that took it and could not load it
     says so until another build of it takes it again, and one that loaded it answers so and takes nothing twice. */
  private async offer(id: string): Promise<void> {
    if (this.offeredLately(id)) return;
    const file = join(this.uploads(), `${id}${PACKED}`);
    let status: number | null = null;
    try {
      const answer = await this.opts.put(id, file, statSync(file).size);
      status = answer.status;
      /* The leader took it before and could not load it on the build it runs: it stays here, for a build that can. */
      const why = status === 422 ? await this.refusedWhy(id, answer.body) : null;
      answer.body?.destroy();
      this.sayAnswer(id, status, why);
    } catch (err) {
      this.sayOnce(`put ${id}`, `Could not send what this machine holds to the company server: ${reasonOf(err)}. It is sent again each minute.`);
    }
    this.offered = { id, at: this.clock(), status };
  }

  /* Offered a moment ago: again a minute after a leader that was busy or out of reach, and only much later after one
     that took it, or could not load it. */
  private offeredLately(id: string): boolean {
    const last = this.offered?.id === id ? this.offered : null;
    if (!last) return false;
    const waitMs = last.status === 201 || last.status === 422 ? (this.opts.againMs ?? RETRY_UPLOAD_MS) : (this.opts.retryMs ?? UPLOAD_AGAIN_MS);
    return this.clock() - last.at < waitMs;
  }

  private sayAnswer(id: string, status: number, why: UploadFail | null): void {
    if (status === 201) this.sayOnce(`taken ${id}`, 'The company server took what this machine held.');
    else if (why) this.sayOnce(`unloaded ${id} ${why}`, `The company server could not load what this machine held: ${UNLOADED[why]}. The upload stays here, and is offered again until a build of the company server loads it.`);
    else this.sayOnce(`refused ${id} ${status}`, `The company server did not take what this machine holds yet (${status}). It is offered again each minute.`);
  }

  /* Why the leader could not load the upload, kept when it was for its schema. */
  private async refusedWhy(id: string, body: Readable | undefined): Promise<UploadFail> {
    const why = await unloadedWhy(body);
    if (why === 'schema') this.unloaded.add(id);
    return why;
  }

  /* The leader has it as a database of its own: the packed copy here is of no use any more. */
  private dropUpload(): void {
    try {
      for (const name of this.names()) rmSync(join(this.uploads(), name), { recursive: true, force: true });
      rmSync(join(this.opts.controlDir, UPLOAD_FILE), { force: true });
    } catch (err) {
      this.sayOnce('drop', `Could not remove the upload this machine made: ${reasonOf(err)}`);
    }
  }

  /* The wipe would take an old database only a person removes: it waits while one is here, and while that cannot be
     told. */
  private async noneKept(): Promise<boolean> {
    let names: string[];
    try {
      names = await this.opts.kept();
    } catch (err) {
      this.sayOnce('kept unknown', `Could not tell whether this machine keeps an old database of the company, so it is not wiped yet: ${reasonOf(err)}`);
      return false;
    }
    if (names.length === 0) return true;
    this.sayOnce('kept', `This machine keeps an old database of the company, ${names.join(', ')}, which only a person removes: it is not wiped while that is here.`);
    return false;
  }

  /* The leader keeps everything this machine held, merged and saved: what the keeper's own folder holds of the copy
     goes, and the updater is asked for the rest. Asked once: the updater keeps the request until every step is done. */
  private async askWipe(): Promise<void> {
    const { controlDir, dir } = this.opts;
    if (existsSync(join(controlDir, WIPE_FILE)) || existsSync(join(controlDir, WIPED_FILE))) return;
    if (!(await this.noneKept())) return;
    try {
      for (const name of KEEPER_FILES) rmSync(join(dir, name), { force: true });
      const server = this.opts.server?.() ?? null;
      writePrivately(join(controlDir, WIPE_FILE), JSON.stringify({ id: randomUUID(), ...(server ? { server } : {}) }));
      this.opts.log("The company server keeps everything this machine held: its database, its dumps and the company's secrets go now.");
    } catch (err) {
      this.sayOnce('wipe', `Could not ask the updater to wipe this machine: ${reasonOf(err)}`);
    }
  }
}
