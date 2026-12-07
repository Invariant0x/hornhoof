import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable } from 'node:stream';
import { describe, expect, it, onTestFinished } from 'vitest';
import { COPY_STATE } from '../src/modules/keeper/copy.js';
import { Leaving, type LeaderSchema } from '../src/modules/keeper/leave.js';
import { RETRY_UPLOAD_MS, UPLOAD_AGAIN_MS, UPLOAD_FILE, UPLOADS_DIR, WIPE_FILE, WIPED_FILE } from '../src/modules/keeper/uploads.js';

/* The schema the leader says it is at: its migrations, of the build whose digest this is; or of a build it names not. */
const SCHEMA: LeaderSchema = { migrations: 179, digest: `sha256:${'a'.repeat(64)}` };
const NAMELESS: LeaderSchema = { migrations: 179, digest: null };

function folder(): string {
  const dir = mkdtempSync(join(tmpdir(), 'hh-leaving-'));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/* The keeper of a machine whose owner lost the scope, with a clock the test moves, and the updater and the leader played
   by the test. */
function stand() {
  const controlDir = folder();
  const dir = folder();
  const lines: string[] = [];
  /* What the leader answers an offer with: a status, a status with a body, or a failure to reach it. */
  const state = { now: 0, halts: 0, haltFails: false, answer: 201 as number | { status: number; body: Readable } | Error, puts: [] as { id: string; bytes: string; length: number }[], server: 'https://acme.hornhoof.test' as string | null, kept: [] as string[] | Error };
  const leaving = new Leaving({
    controlDir,
    dir,
    kept: async () => {
      if (state.kept instanceof Error) throw state.kept;
      return state.kept;
    },
    halt: async () => {
      state.halts += 1;
      if (state.haltFails) throw new Error('the database does not answer');
    },
    put: async (id, file, length) => {
      state.puts.push({ id, bytes: readFileSync(file, 'utf8'), length });
      if (state.answer instanceof Error) throw state.answer;
      return typeof state.answer === 'number' ? { status: state.answer } : state.answer;
    },
    server: () => state.server,
    log: line => lines.push(line),
    clock: () => state.now,
  });
  const asked = () => (existsSync(join(controlDir, UPLOAD_FILE)) ? (JSON.parse(readFileSync(join(controlDir, UPLOAD_FILE), 'utf8')) as { id: string }).id : null);
  const uploads = () => (existsSync(join(controlDir, UPLOADS_DIR)) ? readdirSync(join(controlDir, UPLOADS_DIR)).sort() : []);
  /* The updater answers the request there is: with the packed file and the schema it was made at, or with a line why not.
     An updater of before says no schema. */
  const updater = (ok = true, said = '') => {
    const id = asked()!;
    mkdirSync(join(controlDir, UPLOADS_DIR), { recursive: true });
    if (ok) writeFileSync(join(controlDir, UPLOADS_DIR, `${id}.tar.gz`), `rows of ${id}`);
    writeFileSync(join(controlDir, UPLOADS_DIR, `${id}.${ok ? 'done' : 'failed'}`), ok ? said : 'A table could not be read.\n');
    rmSync(join(controlDir, UPLOAD_FILE));
    return id;
  };
  return { controlDir, dir, lines, state, leaving, asked, uploads, updater, later: (ms: number) => void (state.now += ms) };
}

describe('the keeper of a machine that stops holding the data', () => {
  it('stops its copy before anything else', async () => {
    const s = stand();
    s.state.haltFails = true;
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('wipe');
    /* A copy that could not be stopped is neither read nor wiped. */
    expect([s.asked(), existsSync(join(s.controlDir, WIPE_FILE)), s.state.halts]).toEqual([null, false, 2]);
    expect(s.lines).toEqual(["Could not stop this machine's copy yet: the database does not answer"]);
    s.state.haltFails = false;
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('waiting', undefined, SCHEMA);
    /* Stopped once, and then the updater is asked for what it holds, once. */
    expect(s.state.halts).toBe(3);
    expect(s.asked()).toMatch(/^[0-9a-f-]{36}$/);
    expect(statSync(join(s.controlDir, UPLOAD_FILE)).mode & 0o777).toBe(0o600);
  });

  it('gives the leader what the updater packed, and offers it again until the leader says it has it', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const first = s.asked();
    /* While the updater works, nothing more is asked and nothing is sent. */
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect([s.asked(), s.state.puts]).toEqual([first, []]);
    const id = s.updater();
    /* The leader is busy with another upload: offered again a minute later, the same file. */
    s.state.answer = 409;
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts).toEqual([{ id, bytes: `rows of ${id}`, length: `rows of ${id}`.length }]);
    s.later(UPLOAD_AGAIN_MS);
    s.state.answer = new Error('no leader of the company is in reach');
    await s.leaving.step('waiting', undefined, SCHEMA);
    s.later(UPLOAD_AGAIN_MS);
    s.state.answer = 201;
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts.map(put => put.id)).toEqual([id, id, id]);
    /* Taken: the file stays, and is offered again only much later, in case the leader could not load it. */
    s.later(UPLOAD_AGAIN_MS);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts).toHaveLength(3);
    expect(s.uploads()).toEqual([`${id}.done`, `${id}.tar.gz`]);
    s.later(RETRY_UPLOAD_MS);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts.map(put => put.id)).toEqual([id, id, id, id]);
    expect(s.asked()).toBeNull();
    /* The leader has it as a database: the packed file goes, and nothing is asked or sent any more. */
    await s.leaving.step('received');
    await s.leaving.step('received');
    expect([s.uploads(), s.asked(), s.state.puts.length, existsSync(join(s.controlDir, WIPE_FILE))]).toEqual([[], null, 4, false]);
    /* The leader lost that database before it read it: the machine is asked again, and makes a new upload. */
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.asked()).not.toBe(id);
  });

  it('says why it stops holding the data as the leader says it, and claims no reason the leader did not give', async () => {
    const said = async (why?: 'scope' | 'ranked') => {
      const s = stand();
      await s.leaving.step('waiting', why, SCHEMA);
      return s.lines;
    };
    expect(await said('scope')).toEqual(["This machine's owner does not see the whole company any more: its copy stops, and what it holds goes to the company server."]);
    expect(await said('ranked')).toEqual(["The company's other machines keep its copies now, so this machine keeps none any more: its copy stops, and what it holds goes to the company server."]);
    expect(await said()).toEqual(["This machine holds the company's data no more: its copy stops, and what it holds goes to the company server."]);
  });

  it('offers the upload it made again after a restart, and asks the updater for no other', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const id = s.updater();
    s.state.answer = new Error('the stream to the leader stopped moving');
    await s.leaving.step('waiting', undefined, SCHEMA);
    /* The keeper starts again: the same upload is offered from the start, and nothing new is packed. */
    const put = async (upload: string, file: string, length: number) => {
      s.state.puts.push({ id: upload, bytes: readFileSync(file, 'utf8'), length });
      return { status: 201 };
    };
    const again = new Leaving({ controlDir: s.controlDir, dir: s.dir, halt: async () => undefined, kept: async () => [], put, log: () => undefined, clock: () => s.state.now });
    await again.step('waiting', undefined, SCHEMA);
    expect(s.state.puts.map(put => put.id)).toEqual([id, id]);
    expect([s.asked(), s.uploads()]).toEqual([null, [`${id}.done`, `${id}.tar.gz`]]);
  });

  it('keeps what it holds and says why, once the leader could not load it on the build it runs, and offers it again only much later', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, NAMELESS);
    const id = s.updater();
    const refused = (why: string) => ({ status: 422, body: Readable.from([JSON.stringify({ why })]) });
    s.state.answer = refused('schema');
    await s.leaving.step('waiting', undefined, NAMELESS);
    /* The leader took it before and could not load it: the machine says why in its words, keeps the file and asks for no other. */
    expect(s.lines.at(-1)).toBe(
      "The company server could not load what this machine held: its tables have a column the company server's tables have no more, as they are of an older version. The upload stays here, and is offered again until a build of the company server loads it.",
    );
    expect([s.uploads(), s.asked()]).toEqual([[`${id}.done`, `${id}.tar.gz`], null]);
    /* Not a minute later, as for a leader that is busy: only as long after as after an upload it took. */
    s.later(UPLOAD_AGAIN_MS);
    await s.leaving.step('waiting', undefined, NAMELESS);
    expect(s.state.puts).toHaveLength(1);
    s.later(RETRY_UPLOAD_MS);
    s.state.answer = refused('schema');
    await s.leaving.step('waiting', undefined, NAMELESS);
    expect(s.state.puts).toHaveLength(2);
    expect(s.lines.filter(line => line.startsWith('The company server could not load'))).toHaveLength(1);
    /* A word it does not know is said as a load that failed, and claims no reason. */
    s.later(RETRY_UPLOAD_MS);
    s.state.answer = refused('the moon');
    await s.leaving.step('waiting', undefined, NAMELESS);
    expect(s.lines.at(-1)).toBe('The company server could not load what this machine held: its load failed. The upload stays here, and is offered again until a build of the company server loads it.');
    expect([s.uploads(), s.asked(), s.state.puts.length]).toEqual([[`${id}.done`, `${id}.tar.gz`], null, 3]);
  });

  const LATER: LeaderSchema = { migrations: 180, digest: `sha256:${'b'.repeat(64)}` };
  const request = (s: ReturnType<typeof stand>) => JSON.parse(readFileSync(join(s.controlDir, UPLOAD_FILE), 'utf8')) as unknown;

  it("asks the updater for what it holds at the leader's schema, and for nothing before the leader says it", async () => {
    const s = stand();
    await s.leaving.step('waiting');
    await s.leaving.step('waiting', undefined, null);
    expect(s.asked()).toBeNull();
    expect(s.lines.filter(line => line === 'The company server has not said its schema yet: this machine packs what it holds once it does.')).toHaveLength(1);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(request(s)).toEqual({ id: s.asked(), migrations: 179, digest: SCHEMA.digest });
    /* A leader that names no build is asked at its count alone, which the updater refuses with its reason. */
    const nameless = stand();
    await nameless.leaving.step('waiting', undefined, NAMELESS);
    expect(request(nameless)).toEqual({ id: nameless.asked(), migrations: 179, digest: null });
  });

  it('packs what it holds again once the leader is at another schema than the one its upload was made at', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const id = s.updater(true, `179 ${SCHEMA.digest}\n`);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts.map(put => put.id)).toEqual([id]);
    /* The leader updated: the upload made at its schema before is of no use, and the updater is asked at the new one. */
    s.later(RETRY_UPLOAD_MS);
    await s.leaving.step('waiting', undefined, LATER);
    expect(s.uploads()).toEqual([]);
    expect(request(s)).toEqual({ id: s.asked(), migrations: 180, digest: LATER.digest });
    expect(s.asked()).not.toBe(id);
    expect(s.state.puts).toHaveLength(1);
  });

  /* Another server took the lead, or its view names no build: what was packed at the schema a leader confirmed is no word
     of the one that leads now. */
  it('offers no upload made at a confirmed schema while the leader in reach confirms none, and offers it once that leader confirms the same', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const id = s.updater(true, `179 ${SCHEMA.digest}\n`);
    for (const unconfirmed of [NAMELESS, null]) await s.leaving.step('waiting', undefined, unconfirmed);
    expect(s.state.puts).toEqual([]);
    expect(s.asked()).toBeNull();
    expect(s.uploads()).toEqual([`${id}.done`, `${id}.tar.gz`]);
    expect(s.lines).toContain("The company server in reach has not confirmed its schema: this machine offers what it packed once it does.");
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.state.puts.map(put => put.id)).toEqual([id]);
  });

  it("packs again, at the leader's schema, an upload an updater of before made, once the leader could not load it for its schema", async () => {
    const refused = () => ({ status: 422, body: Readable.from([JSON.stringify({ why: 'schema' })]) });
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const id = s.updater();
    /* Taken is no reason to make it again: only a load that failed for its schema. */
    s.state.answer = 201;
    await s.leaving.step('waiting', undefined, SCHEMA);
    s.later(RETRY_UPLOAD_MS);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect([s.uploads(), s.asked(), s.state.puts.length]).toEqual([[`${id}.done`, `${id}.tar.gz`], null, 2]);
    /* So it is kept while the leader names no build, and made again once it does, whichever build that is. */
    s.later(RETRY_UPLOAD_MS);
    s.state.answer = refused();
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('waiting', undefined, NAMELESS);
    expect([s.uploads(), s.asked(), s.state.puts.length]).toEqual([[`${id}.done`, `${id}.tar.gz`], null, 3]);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.uploads()).toEqual([]);
    expect(request(s)).toEqual({ id: s.asked(), migrations: 179, digest: SCHEMA.digest });
    /* What it makes at that schema is kept while the leader stays there, though the leader could not load it either. */
    const again = s.updater(true, `179 ${SCHEMA.digest}\n`);
    s.state.answer = refused();
    await s.leaving.step('waiting', undefined, SCHEMA);
    s.later(RETRY_UPLOAD_MS);
    s.state.answer = refused();
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect([s.uploads(), s.asked(), s.state.puts.map(put => put.id)]).toEqual([[`${again}.done`, `${again}.tar.gz`], null, [id, id, id, again, again]]);
  });

  /* The head's rule on #2277: an updater of before, which packs at no schema, waits for its update with the reason said,
     and is not asked to pack again and again. */
  it('packs again only once at a schema while the updater says none, and then waits for its update', async () => {
    const refused = () => ({ status: 422, body: Readable.from([JSON.stringify({ why: 'schema' })]) });
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const id = s.updater();
    s.state.answer = refused();
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('waiting', undefined, SCHEMA);
    /* Made again once; the updater says no schema again, and the leader cannot load that either. */
    const again = s.updater();
    s.state.answer = refused();
    await s.leaving.step('waiting', undefined, SCHEMA);
    for (let looks = 0; looks < 3; looks++) {
      s.later(RETRY_UPLOAD_MS);
      s.state.answer = refused();
      await s.leaving.step('waiting', undefined, SCHEMA);
    }
    expect([s.asked(), s.uploads()]).toEqual([null, [`${again}.done`, `${again}.tar.gz`]]);
    expect(s.state.puts.map(put => put.id)).toEqual([id, again, again, again, again]);
    expect(s.lines.filter(line => line.includes('updater packs nothing'))).toEqual([
      "This machine's updater packs nothing at the company server's schema yet: it waits for its update before it packs what this machine holds again.",
    ]);
    /* At a schema the leader confirms anew, once more. */
    const next: LeaderSchema = { migrations: 180, digest: `sha256:${'b'.repeat(64)}` };
    await s.leaving.step('waiting', undefined, next);
    expect(request(s)).toEqual({ id: s.asked(), migrations: 180, digest: next.digest });
  });

  it('asks again for an upload the updater could not make', async () => {
    const s = stand();
    await s.leaving.step('waiting', undefined, SCHEMA);
    const failed = s.updater(false);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect([s.asked(), s.state.puts]).toEqual([null, []]);
    s.later(UPLOAD_AGAIN_MS);
    await s.leaving.step('waiting', undefined, SCHEMA);
    expect(s.asked()).not.toBeNull();
    expect(s.asked()).not.toBe(failed);
    expect(s.uploads()).toEqual([]);
  });

  it('asks for no wipe while it keeps an old database of the company, which it names, nor while it cannot tell', async () => {
    const s = stand();
    writeFileSync(join(s.dir, COPY_STATE), '{}');
    s.state.kept = new Error('the database does not answer');
    await s.leaving.step('wipe');
    s.state.kept = ['hornhoof_old_20250102t030405'];
    await s.leaving.step('wipe');
    await s.leaving.step('wipe');
    expect([existsSync(join(s.controlDir, WIPE_FILE)), existsSync(join(s.dir, COPY_STATE))]).toEqual([false, true]);
    expect(s.lines.slice(1)).toEqual([
      'Could not tell whether this machine keeps an old database of the company, so it is not wiped yet: the database does not answer',
      'This machine keeps an old database of the company, hornhoof_old_20250102t030405, which only a person removes: it is not wiped while that is here.',
    ]);
    /* Once a person removed it, the wipe is asked for. */
    s.state.kept = [];
    await s.leaving.step('wipe');
    expect(existsSync(join(s.controlDir, WIPE_FILE))).toBe(true);
  });

  it('wipes only after the leader keeps what it held', async () => {
    const s = stand();
    for (const name of [COPY_STATE, 'frpc-peer.toml', 'frpc-visit.toml', 'machine.key']) writeFileSync(join(s.dir, name), 'x');
    await s.leaving.step('waiting', undefined, SCHEMA);
    s.updater();
    await s.leaving.step('waiting', undefined, SCHEMA);
    await s.leaving.step('received');
    expect(existsSync(join(s.controlDir, WIPE_FILE))).toBe(false);
    expect(readdirSync(s.dir).sort()).toEqual([COPY_STATE, 'frpc-peer.toml', 'frpc-visit.toml', 'machine.key'].sort());
    await s.leaving.step('wipe');
    const { id, server } = JSON.parse(readFileSync(join(s.controlDir, WIPE_FILE), 'utf8')) as { id: string; server?: string };
    expect(id).toMatch(/^[0-9a-f-]{36}$/);
    /* It names the company's address, which a machine the company was installed on reaches as a worker afterwards. */
    expect(server).toBe('https://acme.hornhoof.test');
    expect(statSync(join(s.controlDir, WIPE_FILE)).mode & 0o777).toBe(0o600);
    /* What the keeper's own folder held of the copy went first; the machine's own key stays. */
    expect(readdirSync(s.dir)).toEqual(['machine.key']);
    /* The updater keeps the request until every step is done, with the step it is at: it is never written over. */
    writeFileSync(join(s.controlDir, WIPE_FILE), JSON.stringify({ id, step: 'volume' }));
    await s.leaving.step('wipe');
    expect(JSON.parse(readFileSync(join(s.controlDir, WIPE_FILE), 'utf8'))).toEqual({ id, step: 'volume' });
    /* A company with no link names none. */
    const plain = stand();
    plain.state.server = null;
    await plain.leaving.step('wipe');
    expect(Object.keys(JSON.parse(readFileSync(join(plain.controlDir, WIPE_FILE), 'utf8')) as object)).toEqual(['id']);
    /* And once it is done, no second wipe is asked for while the leader has not heard of it yet. */
    rmSync(join(s.controlDir, WIPE_FILE));
    writeFileSync(join(s.controlDir, WIPED_FILE), JSON.stringify({ id, at: new Date().toISOString() }));
    await s.leaving.step('wipe');
    expect(existsSync(join(s.controlDir, WIPE_FILE))).toBe(false);
  });
});
