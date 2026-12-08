import { ChildProcess } from 'node:child_process';
import { generateKeyPairSync, randomUUID, X509Certificate } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import http2, { type ClientHttp2Session, type ClientHttp2Stream } from 'node:http2';
import net, { type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { performance as observedTime } from 'node:perf_hooks';
import type { TLSSocket } from 'node:tls';
import { gzipSync } from 'node:zlib';
import { eq, sql as raw } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import type { PGlite } from '@electric-sql/pglite';
import { beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import type { Db } from '../src/db/client.js';
import type { Term } from '../src/db/net.js';
import { loadConfig } from '../src/config.js';
import { encryptSecret } from '../src/crypto/secrets.js';
import { certificates, companies, machines, peerSecrets, people, publicLinks } from '../src/db/schema.js';
import { bundleRows } from '../src/modules/backups/records.js';
import { AGE_KEY_FILE } from '../src/modules/keeper/age-key.js';
import { BUNDLES_DIR } from '../src/modules/keeper/backups.js';
import { REPLICA_FILE } from '../src/modules/keeper/become.js';
import { CERT_FILE, type HeldCertificate } from '../src/modules/keeper/certificate.js';
import { Hander, readHanding } from '../src/modules/keeper/handing.js';
import { Keeper, type HandingParts, type KeeperOptions } from '../src/modules/keeper/keeper.js';
import { LEASE_MS } from '../src/modules/keeper/lease.js';
import { machineKey, type MachineKey } from '../src/modules/keeper/machine-keys.js';
import { CRL_FILE } from '../src/modules/keeper/peer-link.js';
import { BEHIND_MS, SWITCH_MS } from '../src/modules/keeper/switch-step.js';
import { saveLink } from '../src/modules/link/link.js';
import { linkClientId } from '../src/modules/link/client.js';
import { Relay } from '../src/modules/link/relay.js';
import type { SyncCatalog, SyncControllerOptions } from '../src/modules/keeper/sync.js';
import type { Sql } from '../src/modules/keeper/lease-store.js';
import { fakeRelay } from './fake-relay.js';
import { peerConfigFor, type PeerServices } from '../src/modules/link/peer-client.js';
import { certFacts, issueCertificate, makeAuthority, makeCrl } from '../src/modules/network/authority.js';
import { authorityOf, peerSecret } from '../src/modules/network/store.js';
import { readKeeperState } from '../src/modules/keeper/state.js';
import { PeerDoor } from '../src/net/peer-door.js';
import { PeerSessions } from '../src/net/peer-sessions.js';
import { APP_AUTHORITY, PeerServer } from '../src/net/peer-server.js';
import type { Target } from '../src/net/proxy.js';
import { fakeLease } from './fake-lease.js';
import { fixture, setUpCompany, TEST_SECRET, testApp } from './helpers.js';
import { prepareSharedDatabase } from './helpers-db.js';
import { advance, certificate, leaseRound, leaseStep, leaseUntil, networkRound, peerTime, registerKeeper, state as waitForState, tunnelRound, WALL_TIME } from './keeper-peer-time.js';
import { createDelayGate } from './lab/network.js';

/* The keeper's frpc commands are observed, and its child lifecycle is a recorded sample, without waiting on Node or frpc. */
vi.mock('node:child_process', async importOriginal => {
  const original = await importOriginal<typeof import('node:child_process')>();
  class RecordedChild extends original.ChildProcess {
    override kill(signal: NodeJS.Signals | number = 'SIGTERM'): boolean {
      if (this.exitCode !== null || this.signalCode !== null) return false;
      const ended = typeof signal === 'string' ? signal : 'SIGTERM';
      Object.defineProperty(this, 'signalCode', { value: ended });
      queueMicrotask(() => this.emit('exit', null, ended));
      return true;
    }
  }
  return { ...original, ChildProcess: RecordedChild, spawn: () => new RecordedChild() };
});

const MACHINE_ID = `ab12cd34${'0'.repeat(24)}`;
const ignore = (): void => {};

function folder(): string {
  const dir = mkdtempSync(join(tmpdir(), 'hh-keeper-peer-'));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

const ed25519 = (): MachineKey => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519', { publicKeyEncoding: { type: 'spki', format: 'pem' }, privateKeyEncoding: { type: 'pkcs8', format: 'pem' } });
  return { privatePem: privateKey, publicPem: publicKey };
};

/* The company's app, which believes the keeper's address: the test's keeper and the test itself both come from it. */
async function company(withLink = true) {
  const { app, db, config } = await testApp({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: MACHINE_ID });
  await app.ready();
  const client = (db as unknown as { $client: PGlite }).$client;
  await fixture(client, `keeper-peer company ${JSON.stringify(config)}`, () => setUpCompany(app), { at: WALL_TIME });
  const [acme] = await db.select().from(companies);
  const [owner] = await db.select().from(people).where(eq(people.isOwner, true));
  if (withLink) await saveLink(db, config, acme!.id, { name: 'acme', url: 'https://acme.hornhoof.test', key: 'k'.repeat(32), tunnel: { serverAddr: 'relay.hornhoof.test', serverPort: 443, protocol: 'wss' } });
  return { app, db, config, companyId: acme!.id, ownerId: owner!.id };
}

async function listening(app: FastifyInstance, port = 0): Promise<Target> {
  await app.listen({ host: '127.0.0.1', port });
  return { host: '127.0.0.1', port: (app.server.address() as AddressInfo).port };
}

type Stand = Awaited<ReturnType<typeof company>>;

async function keeperBeside(c: Stand, app: Target, dir = folder(), extra: Partial<KeeperOptions> = {}) {
  const lines: string[] = [];
  const offered: { config: string; clientId: string }[] = [];
  /* The real configuration is kept; the recorded child above owns process liveness. */
  const peerClientFor = (services: PeerServices, clientId: string, local: { data: number; app: number }) => {
    offered.push({ config: peerConfigFor(services, { machineId: MACHINE_ID, local }), clientId });
    return { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] };
  };
  const controlDir = folder();
  const keeper = new Keeper({
    config: loadConfig({ HORNHOOF_SECRET: TEST_SECRET, HORNHOOF_CONTROL_DIR: controlDir, HORNHOOF_MACHINE_ID: MACHINE_ID, ACME_DIRECTORY: 'off' }),
    db: c.db,
    lease: fakeLease(),
    app,
    frontHost: null,
    log: line => lines.push(line),
    host: '127.0.0.1',
    ports: { front: 0, linkHttp: 0, linkTls: 0, peer: 0, peerApp: 0 },
    everyMs: 20,
    linkEveryMs: 50,
    peerEveryMs: 20,
    reportEveryMs: 3_600_000,
    dir,
    clientFor: () => ({ program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
    peerClientFor,
    ...extra,
  });
  onTestFinished(() => keeper.stop());
  const ports = await keeper.start();
  const round = async () => {
    await leaseRound(keeper);
    await networkRound(keeper);
    if (extra.reportEveryMs !== undefined) await keeper['identity']!['report']();
    if (extra.backupsEveryMs !== undefined) await keeper['backups']?.round();
    if (extra.sync?.slots) await keeper['keepSlots']();
    if (extra.beatEveryMs !== undefined) await keeper['beating'].tick();
    await tunnelRound(keeper);
  };
  const remove = registerKeeper(keeper);
  const stop = keeper.stop.bind(keeper);
  let stopped = false;
  keeper.stop = async () => {
    if (stopped) return;
    stopped = true;
    remove();
    await stop();
  };
  /* Initial certificate replies and the first network read settle once, with no recurring work competing with them. */
  await certificate(keeper);
  await networkRound(keeper);
  /* A stale certificate can be renewed by that answer. Read again only for it, never while native listen is pending. */
  if (keeper['peers']?.current() && !keeper['peers']['opened']) await networkRound(keeper);
  await tunnelRound(keeper);
  return { keeper, dir, controlDir, lines, ports, offered, round };
}

/* A machine of the company's network: a row with its key, and a certificate of the database's authority for it. */
async function worker(c: Stand, role: 'worker' | 'data' = 'worker') {
  const key = ed25519();
  const [row] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.ownerId, machineKey: `worker-${Math.random()}`, role, signKey: key.publicPem }).returning();
  const authority = (await authorityOf(c.db, c.config))!;
  const issued = await issueCertificate(authority, { machineId: row!.id, role, signKey: key.publicPem });
  await c.db.insert(certificates).values({ serial: issued.serial, machineId: row!.id, until: issued.until });
  return { id: row!.id, key, certPem: issued.certPem, serial: issued.serial, authorityPem: authority.certPem, until: issued.until.toISOString() };
}

type Worker = Omit<Awaited<ReturnType<typeof worker>>, 'until'>;

function sessionOf(port: number, w: Worker): ClientHttp2Session {
  const session = http2.connect(`https://127.0.0.1:${port}`, { ca: w.authorityPem, cert: w.certPem, key: w.key.privatePem, checkServerIdentity: () => undefined });
  session.on('error', ignore);
  onTestFinished(() => void session.destroy());
  return session;
}

/* A stream to the app through the peer link, once the keeper has answered the CONNECT; null when it never did. */
function toApp(session: ClientHttp2Session): Promise<ClientHttp2Stream | null> {
  return new Promise(resolve => {
    const stream = session.request({ ':method': 'CONNECT', ':authority': APP_AUTHORITY });
    stream.on('error', ignore);
    stream.once('response', headers => resolve(Number(headers[':status']) === 200 ? stream : null));
    stream.once('close', () => resolve(null));
  });
}

/* One HTTP request to the app over such a stream, written as bytes. Node's own HTTP client is not used here: with a body
   it writes a string and an empty string in one go, which an HTTP/2 stream of Node 22 sends as garbage. */
async function ask(stream: ClientHttp2Stream, options: { method?: string; path: string; headers?: Record<string, string> }, body?: unknown): Promise<{ status: number; body: string }> {
  const text = body === undefined ? '' : JSON.stringify(body);
  const headers = { host: 'app', connection: 'close', ...(text ? { 'content-type': 'application/json', 'content-length': String(Buffer.byteLength(text)) } : {}), ...options.headers };
  const head = [`${options.method ?? 'GET'} ${options.path} HTTP/1.1`, ...Object.entries(headers).map(([name, value]) => `${name}: ${value}`)].join('\r\n');
  stream.write(Buffer.from(`${head}\r\n\r\n${text}`));
  const chunks: Buffer[] = [];
  for await (const chunk of stream) chunks.push(chunk as Buffer);
  const answer = Buffer.concat(chunks).toString();
  const split = answer.indexOf('\r\n\r\n');
  return { status: Number(answer.slice(9, 12)), body: answer.slice(split + 4) };
}

/* A plain request on a connection of its own, which closes with its answer. */
function send(to: Target, options: http.RequestOptions, body: unknown): Promise<{ status: number; body: string }> {
  return new Promise((resolve, reject) => {
    const text = JSON.stringify(body);
    const out = http.request({ ...to, agent: false, ...options, headers: { 'content-type': 'application/json', 'content-length': String(Buffer.byteLength(text)), ...options.headers } }, res => {
      const chunks: Buffer[] = [];
      res.on('data', (chunk: Buffer) => chunks.push(chunk));
      res.on('end', () => resolve({ status: res.statusCode ?? 0, body: Buffer.concat(chunks).toString() }));
    });
    out.on('error', reject);
    out.end(text);
  });
}

const closed = (session: ClientHttp2Session): Promise<void> => new Promise(resolve => (session.closed || session.destroyed ? resolve() : session.once('close', () => resolve())));

/* A prepared database is the input to these scenarios, rather than work under the first scenario's deadline. */
const preparingDatabase = observedTime.now();
await prepareSharedDatabase();
console.info(`keeper-peer database preparation: ${Math.round(observedTime.now() - preparingDatabase)} ms`);

describe('the peer link in the keeper', () => {
  beforeEach(peerTime);
  it('serves the peer link once its certificate is in, and names each peer to the app by its certificate', async () => {
    const c = await company();
    const { keeper } = await keeperBeside(c, await listening(c.app));
    const { peer } = await keeper.peerPorts();
    const w = await worker(c);

    const health = await ask((await toApp(sessionOf(peer, w)))!, { path: '/api/health' });
    expect(health.status).toBe(200);
    expect(JSON.parse(health.body)).toMatchObject({ ok: true });

    /* Whatever the peer says of itself, the app hears its certificate's name. */
    const reported = await ask((await toApp(sessionOf(peer, w)))!, { method: 'POST', path: '/api/network/report', headers: { 'x-hornhoof-via': 'keeper' } }, { commit: 'w1' });
    expect(reported.status).toBe(204);
    const rows = await c.db.select().from(machines);
    expect(rows.find(row => row.id === w.id)!.commit).toBe('w1');
    expect(rows.find(row => row.networkId === MACHINE_ID)!.commit).not.toBe('w1');
  });

  it("renews a peer's certificate through the app, for its own row and key", async () => {
    const c = await company();
    const { keeper } = await keeperBeside(c, await listening(c.app));
    const { peer } = await keeper.peerPorts();
    const w = await worker(c);
    const renewed = await ask((await toApp(sessionOf(peer, w)))!, { method: 'POST', path: '/api/network/certificate', headers: { 'x-hornhoof-via': 'keeper' } }, { signKey: w.key.publicPem });
    expect(renewed.status).toBe(200);
    expect(certFacts((JSON.parse(renewed.body) as HeldCertificate).certPem)).toMatchObject({ machineId: w.id, role: 'worker' });
  });

  it("keeps the network routes from the keeper's other doors", async () => {
    const c = await company();
    const { ports } = await keeperBeside(c, await listening(c.app));
    for (const port of [ports.front, ports.linkHttp]) {
      const res = await send({ host: '127.0.0.1', port }, { method: 'POST', path: '/api/network/certificate', headers: { 'x-hornhoof-via': 'keeper' } }, { signKey: ed25519().publicPem });
      expect(res.status).toBe(403);
      expect((JSON.parse(res.body) as { error: { reason: string } }).error.reason).toBe('not_keeper');
    }
  });

  it("answers a data machine's beat, its ask for the next term and a switch it takes part in none of", async () => {
    const c = await company();
    const { keeper } = await keeperBeside(c, await listening(c.app));
    const session = sessionOf((await keeper.peerPorts()).peer, await worker(c, 'data'));
    const post = async (path: string, body: unknown): Promise<{ status: number; body: unknown }> => {
      const stream = session.request({ ':method': 'POST', ':path': path, 'content-type': 'application/json' });
      const status = new Promise<number>(resolve => stream.once('response', headers => resolve(Number(headers[':status']))));
      stream.end(JSON.stringify(body));
      let text = '';
      for await (const chunk of stream) text += String(chunk);
      return { status: await status, body: text ? JSON.parse(text) : null };
    };

    /* A beat is the keeper's own to judge: one that is no beat, and one from a machine it counts no peer of, are refused. */
    expect((await post('/peer/beat', { machine: 'nobody' })).status).toBe(400);
    const stranger = { machine: `ef56${'0'.repeat(28)}`, host: 'mac', stance: { kind: 'follow', term: null }, number: 1, reach: null, ready: false, full: false };
    expect((await post('/peer/beat', stranger)).status).toBe(403);
    /* Asked for the next term, it says where it stands, as its own beat. */
    expect(await post('/peer/promise', {})).toMatchObject({ status: 200, body: { machine: MACHINE_ID } });
    /* A keeper that takes part in no planned switch has none to answer. */
    expect(await post('/peer/switch/any', {})).toEqual({ status: 404, body: { ok: false } });
  });

  it('reads revocations as they come: the open session closes, a new one is refused, and the list is kept', async () => {
    const c = await company();
    const { keeper, dir } = await keeperBeside(c, await listening(c.app));
    const { peer } = await keeper.peerPorts();
    const w = await worker(c);
    const session = sessionOf(peer, w);
    expect(await toApp(session)).not.toBeNull();

    await c.db.update(certificates).set({ revokedAt: new Date() }).where(eq(certificates.serial, w.serial));
    await networkRound(keeper);
    await waitForState(() => keeper['peers']!.revoked().has(w.serial));
    await closed(session);
    await waitForState(() => (JSON.parse(readFileSync(join(dir, CRL_FILE), 'utf8')) as { serials: string[] }).serials.includes(w.serial));
    const again = sessionOf(peer, w);
    expect(await toApp(again)).toBeNull();
  });

  it('opens the peer link only after checking its certificate and its list with the app', async () => {
    const c = await company();
    const target = await listening(c.app);
    const first = await keeperBeside(c, target);
    const { peer } = await first.keeper.peerPorts();
    const w = await worker(c);
    expect(await toApp(sessionOf(peer, w))).not.toBeNull();
    await first.keeper.stop();
    /* The keeper's folder holds a current certificate and a list that does not name the worker, whom the database has
       revoked since. Its app does not answer. */
    await c.db.update(certificates).set({ revokedAt: new Date() }).where(eq(certificates.serial, w.serial));
    expect((JSON.parse(readFileSync(join(first.dir, CRL_FILE), 'utf8')) as { serials: string[] }).serials).toEqual([]);
    /* Keep the address bound while the app is unavailable, rather than race another process for a closed port. */
    let available = false;
    const back = http.createServer((req, res) => {
      if (!available) { req.socket.destroy(); return; }
      void c.app.inject({ method: req.method as 'GET', url: req.url!, headers: { 'x-hornhoof-via': String(req.headers['x-hornhoof-via'] ?? '') }, remoteAddress: '127.0.0.1' }).then(answer => {
        res.writeHead(answer.statusCode, { 'content-type': 'application/json' }).end(answer.body);
      });
    });
    await new Promise<void>(resolve => back.listen(0, '127.0.0.1', resolve));
    const away: Target = { host: '127.0.0.1', port: (back.address() as AddressInfo).port };
    onTestFinished(() => void back.close());
    const second = await keeperBeside(c, away, first.dir, { holdMs: 0 });
    let open = false;
    void second.keeper.peerPorts().then(() => (open = true));
    await waitForState(() => second.lines.some(line => line.startsWith("The keeper cannot read the network's state")));
    expect(open).toBe(false);

    /* The app is back where the keeper asks. */
    available = true;
    await networkRound(second.keeper);
    await second.keeper.peerPorts();
    const ports = await second.keeper.peerPorts();
    expect(await toApp(sessionOf(ports.peer, w))).toBeNull();
  });

  it('takes a new certificate when the database does not know its own', async () => {
    const c = await company();
    const dir = folder();
    /* As after a failed update whose database was restored: a certificate of another authority, for another row. */
    const key = machineKey(dir);
    const stranger = await makeAuthority('00000000-0000-4000-8000-00000000000f');
    const other = '11111111-0000-4000-8000-000000000001';
    const issued = await issueCertificate(stranger, { machineId: other, role: 'data', signKey: key.publicPem });
    const stale: HeldCertificate = { machine: other, role: 'data', certPem: issued.certPem, authorityPem: stranger.certPem, until: issued.until.toISOString() };
    writeFileSync(join(dir, CERT_FILE), JSON.stringify(stale));

    const { keeper } = await keeperBeside(c, await listening(c.app), dir);
    const { peer } = await keeper.peerPorts();
    const authority = (await authorityOf(c.db, c.config))!;
    expect(keeper.certificate()!.authorityPem).toBe(authority.certPem);
    const w = await worker(c);
    const session = sessionOf(peer, w);
    expect(await toApp(session)).not.toBeNull();
    const served = (session.socket as TLSSocket).getPeerX509Certificate()!;
    expect(served.checkIssued(new X509Certificate(authority.certPem))).toBe(true);
  });

  it('offers the peer link and the app through the relay while the company has a link', async () => {
    const c = await company();
    const { keeper, offered } = await keeperBeside(c, await listening(c.app));
    const ports = await keeper.peerPorts();
    await waitForState(() => offered.length > 0);
    const said = (await c.app.inject({ url: '/api/network/peers', headers: { 'x-hornhoof-via': 'keeper' }, remoteAddress: '127.0.0.1' })).json() as { link: { appSecret: string; dataSecret: string } };
    expect(offered[0]!.clientId).toBe('acme-ab12cd34-peer');
    expect(offered[0]!.config).toContain('clientID = "acme-ab12cd34-peer"');
    expect(offered[0]!.config).toContain(`name = "acme-ab12cd34-data"\ntype = "stcp"\nsecretKey = "${said.link.dataSecret}"\nlocalIP = "127.0.0.1"\nlocalPort = ${ports.peer}`);
    expect(offered[0]!.config).toContain(`name = "acme-ab12cd34-app"\ntype = "stcp"\nsecretKey = "${said.link.appSecret}"\nlocalIP = "127.0.0.1"\nlocalPort = ${ports.peerApp}`);
  });

  it('hands over to a copy that receives the final WAL position only through the relay', async () => {
    const c = await company();
    const copyId = 'c0'.repeat(16);
    const slot = `copy_${copyId.slice(0, 16)}_1`;
    const w = '0/3000000';
    const db = net.createServer(socket => void socket.on('error', ignore).on('data', chunk => socket.write(chunk)));
    await new Promise<void>(resolve => db.listen(0, '127.0.0.1', resolve));
    onTestFinished(() => void db.close());
    const client = (c.db as unknown as { $client: PGlite }).$client;
    const sql: Sql = { query: (text, params) => client.query(text, params) };
    const dir = folder();
    const controlDir = folder();
    const request = randomUUID();
    const lease = fakeLease({ take: async () => ({ number: 1, machine: MACHINE_ID, split: false }) });
    await c.db.insert(peerSecrets).values({ kind: 'visit', secretEnc: encryptSecret(JSON.stringify({ name: 'acme', key: 'test visitor key' }), c.config.secret) });
    let applied = false;
    let go: unknown;
    const { keeper } = await keeperBeside(c, await listening(c.app), dir, {
      lease, dbTarget: { host: '127.0.0.1', port: (db.address() as AddressInfo).port },
      handing: parts => new Hander({
        ...parts, dir, controlDir, sql, secret: Buffer.from(TEST_SECRET, 'base64'), machine: { networkId: MACHINE_ID },
        sync: {
          named: () => copyId, generation: () => 1,
          record: () => ({ state: 'on', copy: copyId, epoch: 1, generation: 1, at: 1 }),
          copies: () => [{ name: slot, networkId: copyId, state: 'sync' }],
        },
        peer: () => ({ request: async (_method, path, body) => {
          if (path.endsWith('/go')) go = body;
          if (path.includes('/state')) return { status: 200, body: {
            state: 'leading', switch: request, term: { number: 2, machine: copyId, split: false },
            slots: { [MACHINE_ID]: `copy_${MACHINE_ID.slice(0, 16)}_2` },
          } };
          return { status: 200, body: { ok: true } };
        } }),
        exit: ignore, wal: { position: async () => w, slots: async () => [{ name: slot, read: true, atW: applied }] },
        log: ignore,
      }),
    });
    const hander = keeper['hander'] as Hander;
    const leader = (await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID)))[0]!;
    const peerPort = (await keeper.peerPorts()).peer;
    const copy = await worker(c, 'data');
    await c.db.update(machines).set({ networkId: copyId, serverOrder: 2, copyName: slot, copyState: 'ready' }).where(eq(machines.id, copy.id));
    await networkRound(keeper);
    await tunnelRound(keeper);
    const relay = createDelayGate({ schedule: {
      now: () => performance.now(),
      after: (_ms, deliver) => {
        const turn = setImmediate(deliver);
        return () => clearImmediate(turn);
      },
      noteLocal: work => work,
    } });
    const visit = await relay.tcpProxy({ host: '127.0.0.1', port: peerPort });
    const tunnel = keeper['peers']!['tunnel']!;
    await waitForState(() => tunnel['child'] !== null);
    tunnel['child']!.once('exit', () => relay.setCut(true));
    const sessions = new PeerSessions({
      held: () => ({ ...copy, machine: copy.id, role: 'data' }), key: copy.key, revoked: () => new Set(), own: () => [], log: ignore,
    });
    onTestFinished(() => sessions.close());
    sessions.use([{ machine: leader.id, networkId: MACHINE_ID, addresses: [], peerPort: null, relayPort: visit.port }]);
    await waitForState(() => sessions.leader()?.path === 'relay');
    const replication = await sessions.connectDb();

    await c.db.execute(raw`INSERT INTO net.move (request, machine_id, from_machine_id, asked_by, asked_at, state)
      VALUES (${request}, ${copy.id}, ${leader.id}, ${c.ownerId}, to_timestamp(${Date.now() / 1000}), 'preparing')`);
    await hander.look();
    await hander.look();
    await hander.look();
    expect(keeper.mode()).toBe('read');
    expect(readHanding(dir)).toMatchObject({ phase: 'stopped', fenced: true, w });
    for (let n = 0; n < 2; n++) {
      advance(3000);
      await tunnelRound(keeper);
    }
    applied = await new Promise<boolean>(resolve => {
      if (replication.destroyed) return resolve(false);
      replication.once('close', () => resolve(false));
      replication.once('data', chunk => resolve(String(chunk) === w));
      replication.write(w);
    });
    advance(SWITCH_MS - BEHIND_MS - 6000);
    await hander.look();
    expect(readHanding(dir)).toMatchObject({ phase: 'go', reason: null, w });
    expect(go).toEqual({ switch: request, w, copies: [] });
    for (let n = 0; n < 2; n++) {
      advance(3000);
      await tunnelRound(keeper);
    }
    expect(relay.cut()).toBe(false);
    await hander.look();
    await hander.look();
    expect(readHanding(dir)).toBeNull();
    expect(existsSync(join(controlDir, REPLICA_FILE))).toBe(true);
  });

  it('offers nothing through the relay for a company without a link, and still serves the peer port', async () => {
    const c = await company(false);
    const { keeper, offered, lines } = await keeperBeside(c, await listening(c.app));
    const { peer } = await keeper.peerPorts();
    expect(await c.db.select().from(publicLinks)).toEqual([]);
    expect(await toApp(sessionOf(peer, await worker(c)))).not.toBeNull();
    /* The app has been asked many times over by now, and no answer of it names a link to offer through. */
    expect(offered).toEqual([]);
    expect(lines.filter(line => line.startsWith('Offering this machine'))).toEqual([]);
  });

  it("makes the company's backups, reports its key for them, and serves bundles only to their holders", async () => {
    const c = await company(false);
    const { keeper, controlDir, dir } = await keeperBeside(c, await listening(c.app), folder(), { backupsEveryMs: 20, reportEveryMs: 20, backupKeysRetryMs: 20 });
    const serverRow = async () => (await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID)))[0];
    /* Its key for backups is kept for the keeper alone, and its public half reaches the company. */
    await waitForState(() => keeper['backups'] !== null);
    await keeper['identity']!['report']();
    await waitForState(async () => Boolean((await serverRow())?.ageKey));
    expect((await serverRow())!.ageKey).toMatch(/^age1[0-9a-z]{58}$/);
    expect(statSync(join(dir, AGE_KEY_FILE)).mode & 0o777).toBe(0o600);
    /* It asks the updater for a dump at once; the test dumps in the updater's place. */
    const request = join(controlDir, 'dump.json');
    await keeper['backups']!.round();
    await waitForState(() => existsSync(request));
    const { id } = JSON.parse(readFileSync(request, 'utf8')) as { id: string };
    mkdirSync(join(controlDir, 'dumps'));
    writeFileSync(join(controlDir, 'dumps', `${id}.sql.gz`), gzipSync('-- a dump of the hornhoof database\n'));
    writeFileSync(join(controlDir, 'dumps', `${id}.json`), JSON.stringify({ id, reason: 'timer', at: new Date().toISOString(), migrations: 106 }));
    await keeper['backups']!.round();
    await waitForState(async () => (await bundleRows(c.db)).length === 1);
    const [row] = await bundleRows(c.db);
    expect(row).toMatchObject({ id, signer: (await serverRow())!.id, recipients: [(await serverRow())!.ageKey], reason: 'timer' });
    await waitForState(() => !existsSync(request) && readdirSync(join(controlDir, 'dumps')).length === 0);
    await keeper['identity']!['report']();
    await waitForState(async () => (await serverRow())!.heldBackups.includes(id));
    /* The sealed bundle holds none of the dump in the clear. */
    expect(readFileSync(join(dir, BUNDLES_DIR, `${id}.age`)).includes('a dump of the hornhoof database')).toBe(false);

    /* A machine of the company that was not picked to hold it gets none of it through the peer link. */
    const w = await worker(c);
    const session = sessionOf((await keeper.peerPorts()).peer, w);
    const statusOf = (path: string, method = 'GET') => new Promise<number | null>(resolve => {
      const stream = session.request({ ':method': method, ':path': path }, { endStream: true });
      stream.on('error', ignore);
      stream.once('response', headers => resolve(Number(headers[':status'])));
      stream.once('close', () => resolve(null));
      stream.resume();
    });
    expect(await statusOf(`/peer/backups/${id}`)).toBe(403);
    expect(await statusOf(`/peer/backups/${id.replace(/^./, id.startsWith('0') ? '1' : '0')}`)).toBe(404);
    expect(await statusOf(`/peer/backups/${id}`, 'PUT')).toBe(403);
  });

  it('takes what a machine that left the data uploads, and from no other machine', async () => {
    const c = await company(false);
    const { keeper, controlDir } = await keeperBeside(c, await listening(c.app), folder(), { peerEveryMs: 20 });
    const { peer } = await keeper.peerPorts();
    const w = await worker(c);
    const session = sessionOf(peer, w);
    const put = (bytes: Buffer) => new Promise<number | null>(resolve => {
      const stream = session.request({ ':method': 'PUT', ':path': `/peer/upload/${randomUUID()}`, 'content-length': bytes.length });
      stream.on('error', ignore);
      stream.once('response', headers => resolve(Number(headers[':status'])));
      stream.once('close', () => resolve(null));
      stream.resume();
      stream.end(bytes);
    });
    /* A machine that owes nothing is refused. */
    expect(await put(Buffer.from('rows'))).toBe(403);
    expect(existsSync(join(controlDir, 'load.json'))).toBe(false);
    /* Its owner lost the scope: the app names it, and the keeper takes its upload and asks the updater to load it. */
    /* An id of the length older installs have, which is a machine's id as much as today's. */
    const networkId = `77cc${'3'.repeat(28)}`;
    await c.db.update(machines).set({ networkId, uploadState: 'waiting', dataLeftAt: new Date() }).where(eq(machines.id, w.id));
    await networkRound(keeper);
    await waitForState(() => keeper['peers']!.current()!.uploads.some(one => one.machine === w.id));
    expect(await put(Buffer.from('rows'))).toBe(201);
    const load = JSON.parse(readFileSync(join(controlDir, 'load.json'), 'utf8')) as { machine: string; file: string; database: string; unpackMax: number };
    expect(load.machine).toBe(w.id);
    expect(load.database).toMatch(/^hornhoof_upload_77cc333333333333_[0-9]{8}t[0-9]{6}$/);
    expect(load.unpackMax).toBeGreaterThan(2 ** 30);
    expect(readFileSync(load.file, 'utf8')).toBe('rows');
    expect(load.file.startsWith(join(controlDir, 'uploads', `${networkId}-`))).toBe(true);
  });

  it('writes what it sent each machine', async () => {
    const c = await company(false);
    const best = { 'bbbbbbbb-0000-4000-8000-00000000000b': { mbps: 80, at: '2026-11-11T12:00:00.000Z' } };
    let running = 0;
    const { keeper, controlDir } = await keeperBeside(c, await listening(c.app), folder(), { throughput: { start: () => void (running += 1), stop: () => void (running -= 1), best: () => best } });
    keeper['giveWord']();
    await waitForState(() => readKeeperState(controlDir)?.throughput !== undefined);
    expect(readKeeperState(controlDir)!.throughput).toEqual(best);
    expect(running).toBe(1);
    await keeper.stop();
    expect(running).toBe(0);
  });

  it('reports the address its copies saw', async () => {
    const c = await company(false);
    const saw = { addresses: ['192.168.1.9'] };
    /* What dials the copies, as far as the report asks it. */
    const dial = { seen: () => saw.addresses, use: () => undefined, close: async () => undefined, reaches: () => false } as unknown as PeerSessions;
    const { keeper } = await keeperBeside(c, await listening(c.app), folder(), { addresses: ['192.168.1.5'], reportEveryMs: 20, copies: { dial } });
    const own = async () => (await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID)))[0]?.addresses ?? [];
    /* Its own address first, then the one a copy saw it come from: a machine that moved is found there. */
    await keeper['identity']!['report']();
    await waitForState(async () => (await own()).length === 2);
    expect(await own()).toEqual(['192.168.1.5', '192.168.1.9']);
    /* What a session through the relay sees is this machine's own loopback, which is no address of it. */
    saw.addresses = ['127.0.0.1'];
    await keeper['identity']!['report']();
    await waitForState(async () => (await own()).length === 1);
    expect(await own()).toEqual(['192.168.1.5']);
  });

  it('reports peer HTTP/2 limit episodes from the leading keeper to Operations once per episode', async () => {
    const c = await company(false);
    const { agents: agentsTable, departments: departmentsTable, jobs: jobsTable, subscriptions: subscriptionsTable } = await import('../src/db/schema.js');
    const [sub] = await c.db.select().from(subscriptionsTable);
    await c.db.update(subscriptionsTable).set({ status: 'ready' }).where(eq(subscriptionsTable.id, sub!.id));
    const [ops] = await c.db.insert(departmentsTable).values({ companyId: c.companyId, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [fixer] = await c.db
      .insert(agentsTable)
      .values({ companyId: c.companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: sub!.id })
      .returning();

    const { keeper } = await keeperBeside(c, await listening(c.app), folder(), { reportEveryMs: 3_600_000 });
    const { peer } = await keeper.peerPorts();
    const w = await worker(c);

    /* Open 17 sessions from the same worker machine: the 17th hits the per-machine session limit (429). */
    const opened = Array.from({ length: 17 }, () => sessionOf(peer, w));
    const statuses = await Promise.all(
      opened.map(
        s =>
          new Promise<number | null>(resolve => {
            const st = s.request({ ':method': 'GET', ':path': '/peer/hello' });
            st.on('error', ignore);
            st.once('response', h => resolve(Number(h[':status'])));
            st.once('close', () => resolve(null));
            st.end();
          }),
      ),
    );
    expect(statuses.filter(code => code === 200)).toHaveLength(16);
    expect(statuses.filter(code => code === 429)).toHaveLength(1);

    await keeper['identity']!['report']();
    await keeper['identity']!['report']();
    const turns = await c.db.select().from(jobsTable).where(eq(jobsTable.agentId, fixer!.id));
    expect(turns).toHaveLength(1);
    expect(turns[0]!.prompt).toContain(`on machine ${w.id}.`);
  });

  it('opens a door to a copy its app names', async () => {
    const c = await company(false);
    const target = await listening(c.app);
    /* A copy of the company: its row, its certificate, and its peer link with a database that sends back what it gets. */
    const copyNetworkId = `99bb2233${'2'.repeat(24)}`;
    const key = ed25519();
    const db = net.createServer(socket => void socket.on('error', ignore).on('data', chunk => socket.write(`copy: ${String(chunk)}`)));
    await new Promise<void>(resolve => db.listen(0, '127.0.0.1', resolve));
    onTestFinished(() => void db.close());
    const { keeper, controlDir } = await keeperBeside(c, target, folder(), { copies: { doorHost: '127.0.0.1', allowed: async () => ['127.0.0.1'], everyMs: 20, sessions: { everyMs: 20, helloMs: 20 } } });
    await waitForState(() => keeper.certificate() !== null);
    const authority = (await authorityOf(c.db, c.config))!;
    const [row] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.ownerId, machineKey: 'copy-1', role: 'data', networkId: copyNetworkId, signKey: key.publicPem }).returning();
    const issued = await issueCertificate(authority, { machineId: row!.id, role: 'data', signKey: key.publicPem });
    const door = new PeerDoor({ app: target });
    await door.start();
    onTestFinished(() => door.stop());
    const peers = new PeerServer({
      held: () => ({ machine: row!.id, role: 'data', certPem: issued.certPem, authorityPem: authority.certPem, until: issued.until.toISOString() }), key,
      crl: () => crlPem, revoked: () => new Set<string>(), door, db: { host: '127.0.0.1', port: (db.address() as AddressInfo).port },
      hello: () => ({ machine: row!.id, role: 'data', lead: false, commit: 'c0ffee' }), log: ignore,
    });
    const crlPem = await makeCrl(authority, []);
    onTestFinished(() => peers.close());
    const peerPort = await peers.listen(0, 'peer', '127.0.0.1');
    await c.db.update(machines).set({ addresses: ['127.0.0.1'], peerPort }).where(eq(machines.id, row!.id));
    const doorsSaid = () => readKeeperState(controlDir)?.doors ?? {};
    expect(doorsSaid()).toEqual({});

    c.app.ctx.doorsWanted = async () => [copyNetworkId];
    await networkRound(keeper);
    await waitForState(() => copyNetworkId in doorsSaid());
    await waitForState(() => keeper['links']!['dial']!.reaches(row!.id));
    const said = (port: number): Promise<string> =>
      new Promise(resolve => {
        const socket = net.connect({ host: '127.0.0.1', port });
        socket.on('error', () => resolve('closed'));
        socket.once('close', () => resolve('closed'));
        socket.once('data', chunk => (resolve(String(chunk)), socket.destroy()));
        socket.write('ping');
      });
    const port = doorsSaid()[copyNetworkId]!;
    expect(await said(port)).toBe('copy: ping');
    /* Named no more, the door closes and the word forgets it. */
    c.app.ctx.doorsWanted = async () => [];
    await networkRound(keeper);
    await waitForState(() => Object.keys(doorsSaid()).length === 0);
    expect(await said(port)).toBe('closed');
  });

  it('beats as the leader', async () => {
    const c = await company(false);
    const target = await listening(c.app);
    const copyNetworkId = `99bb2233${'2'.repeat(24)}`;
    const key = ed25519();
    /* A lease store that can be told to take no term, and a clock the test moves. */
    const able = { take: true };
    const skew = { ms: 0 };
    const lease = fakeLease({ take: () => (able.take ? Promise.resolve({ number: 4, machine: MACHINE_ID, split: false }) : Promise.reject(new Error('the database is down'))) });
    const { keeper } = await keeperBeside(c, target, folder(), {
      lease, beatEveryMs: 20, now: () => ({ wall: Date.now() + skew.ms, mono: performance.now() + skew.ms }),
      copies: { doorHost: '127.0.0.1', allowed: async () => ['127.0.0.1'], everyMs: 20, sessions: { everyMs: 20, helloMs: 20 } },
    });
    await leaseUntil(keeper, () => keeper.certificate() !== null && keeper.mode() === 'lead');
    const authority = (await authorityOf(c.db, c.config))!;
    const [row] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.ownerId, machineKey: 'copy-1', hostname: 'mac', role: 'data', networkId: copyNetworkId, signKey: key.publicPem }).returning();
    const issued = await issueCertificate(authority, { machineId: row!.id, role: 'data', signKey: key.publicPem });
    await c.db.insert(certificates).values({ serial: issued.serial, machineId: row!.id, until: issued.until });
    const door = new PeerDoor({ app: target });
    await door.start();
    onTestFinished(() => door.stop());
    /* The copy's keeper, as far as beats go: it keeps each one it gets and answers with its own. */
    const follows = { machine: copyNetworkId, host: 'mac', stance: { kind: 'follow', term: null }, number: 2, reach: null, ready: false, full: false };
    const heard: { from: string; path: string; body: { machine: string; host: string; stance: { kind: string; term?: unknown; lease?: string; sync?: unknown; until?: number }; ready: boolean; full: boolean; reach: string | null } }[] = [];
    const crlPem = await makeCrl(authority, []);
    const peers = new PeerServer({
      held: () => ({ machine: row!.id, role: 'data', certPem: issued.certPem, authorityPem: authority.certPem, until: issued.until.toISOString() }), key,
      crl: () => crlPem, revoked: () => new Set<string>(), door, db: null,
      hello: () => ({ machine: row!.id, role: 'data', lead: false, commit: 'c0ffee' }), log: ignore,
      switches: { handle: async (peer, _method, path, body) => (heard.push({ from: peer.machine, path, body: body as (typeof heard)[number]['body'] }), { status: 200, body: follows }) },
    });
    onTestFinished(() => peers.close());
    const peerPort = await peers.listen(0, 'peer', '127.0.0.1');
    await c.db.update(machines).set({ addresses: ['127.0.0.1'], peerPort }).where(eq(machines.id, row!.id));

    /* It tells the copy each second that it leads, under which term and until when, and that commits wait for no copy. */
    await networkRound(keeper);
    await waitForState(() => keeper['links']!['dial']!.reaches(row!.id));
    await keeper['beating'].tick();
    await waitForState(() => heard.some(beat => beat.body.stance.kind === 'lead'));
    const [own] = await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID));
    const beat = heard.find(one => one.body.stance.kind === 'lead')!;
    expect([beat.from, beat.path]).toEqual([own!.id, '/peer/beat']);
    expect(beat.body).toMatchObject({ machine: MACHINE_ID, stance: { kind: 'lead', term: { number: 4, machine: MACHINE_ID, split: false }, lease: 'normal', sync: null }, ready: true, full: false });
    expect(beat.body.stance.until).toBeGreaterThan(Date.now());
    expect(Number.isNaN(Date.parse(beat.body.reach ?? ''))).toBe(false);
    /* Its hello names its term to whoever asks. */
    const hello = async () => {
      const stream = sessionOf((await keeper.peerPorts()).peer, { id: row!.id, key, certPem: issued.certPem, serial: issued.serial, authorityPem: authority.certPem }).request({ ':method': 'GET', ':path': '/peer/hello' });
      let text = '';
      for await (const chunk of stream) text += String(chunk);
      return JSON.parse(text) as { lead: boolean; term: unknown; sync: unknown; moving: unknown };
    };
    expect(await hello()).toMatchObject({ lead: true, term: { number: 4, machine: MACHINE_ID, split: false }, sync: null, moving: null });
    /* The copy's answers are kept as what it said last. */
    await waitForState(() => keeper.beats().answer(copyNetworkId) !== null);
    expect(keeper.beats().last(copyNetworkId)?.beat).toEqual(follows);

    /* Its lease ends and none can be taken: it goes on beating, as a keeper that would lead and holds no lease. */
    able.take = false;
    skew.ms = 60_000;
    await leaseRound(keeper);
    await keeper['beating'].tick();
    await waitForState(() => heard.at(-1)?.body.stance.kind === 'idle');
    expect(heard.at(-1)!.body.stance).toEqual({ kind: 'idle', term: { number: 4, machine: MACHINE_ID, split: false } });
    expect(await hello()).toMatchObject({ lead: false, term: null });
  });

  /* The test's own clocks: its intervals, Date and performance are fake and move only when the test steps them, so the
     seconds a lease and a window take pass with no real wait, however busy the machine is. */
  /* A keeper's intervals in the stepped tests' own time: a tick every 400 ms of its clocks, as those tests were written for. */
  const STEPPED = { everyMs: 400, linkEveryMs: 1_000, peerEveryMs: 400 } as const;
  function steppedClock() {
    const began = performance.now();
    const now = (): { wall: number; mono: number } => ({ wall: Date.now(), mono: performance.now() - began });
    const step = leaseStep;
    const stepUntil = async (check: () => boolean): Promise<void> => {
      await waitForState(async () => { if (check()) return true; await step(STEPPED.everyMs); return check(); });
    };
    return { now, step, stepUntil };
  }
  const OWN_CLIENT = linkClientId('acme', MACHINE_ID);
  type Name = { state: 'held' | 'empty'; client: string | null; generation: number };
  /* What a keeper whose lease takes proofs goes by, as the test sets it. */
  function proving(now: () => { wall: number; mono: number }, said: { needed: boolean; link: 'self' | 'other' | 'silent' | 'stalls'; name: Name }) {
    const did: string[] = [];
    const probes: string[] = [];
    const proofs: NonNullable<KeeperOptions['proofs']> = {
      needed: async () => said.needed,
      others: async () => [],
      probe: async nonce => {
        probes.push(nonce);
        /* A tunnel that stalls: no answer at all, until the probe gives the question up. */
        if (said.link === 'stalls') return new Promise<never>(() => {});
        return said.link === 'silent' ? null : { machine: said.link === 'self' ? MACHINE_ID : 'b0'.repeat(16), nonce };
      },
      ownTerm: async () => null,
      poll: async () => ({ sent: now(), replied: now().mono, route: { known: true, ...said.name, since: 0, relayStarted: 100, evictionBound: 30, sync: { state: 'off', copy: null, epoch: 1, generation: said.name.generation, at: null } }, health: { up: true, relayStarted: 100 } }),
      follow: async () => void did.push('follow'),
      everyMs: STEPPED.everyMs,
    };
    return { proofs, did, probes };
  }

  it('renews by itself until a copy finished, then only on a proof, and ends its lease when another machine answers at its link', async ({ signal }) => {
    const c = await company();
    const clock = { wall: Date.now(), mono: 0 };
    const now = () => ({ ...clock });
    const said = { needed: false, link: 'self' as 'self' | 'other' | 'silent', name: { state: 'held', client: OWN_CLIENT, generation: 7 } as Name };
    const p = proving(now, said);
    /* A deferred answer, on the event loop rather than a real-time deadline. Machine load cannot age the lease. */
    const probe = p.proofs.probe;
    p.proofs.probe = async (nonce, link) => {
      await new Promise<void>(resolve => setImmediate(resolve));
      return probe(nonce, link);
    };
    const lease = fakeLease();
    const ports = { front: 0, linkHttp: 0, linkTls: 0, peer: 0, peerApp: 0 };
    const { keeper, lines } = await keeperBeside(c, await listening(c.app), folder(), { lease, now, proofs: p.proofs, ports });
    await waitForState(() => Boolean(keeper['ownLink']()));
    const step = async (ms = 20) => {
      clock.wall += ms;
      clock.mono += ms;
      vi.setSystemTime(clock.wall);
      await keeper['readNeeded']();
      if (said.needed) {
        if (keeper['holder'].standing()) await keeper['leaseProofs']!.tick();
        else await keeper['reentry']!.tick();
      }
      await keeper['holder'].tick();
      keeper['giveWord']();
    };
    const stepUntil = (check: () => boolean) => waitForState(async () => { signal.throwIfAborted(); await step(); return check(); });
    const renewals = () => lease.calls.filter(call => call.method === 'renew').length;
    await stepUntil(() => keeper.mode() === 'lead' && renewals() > 3);
    /* Alone with the data it asks nobody: its lease is its own word. */
    expect([p.probes, keeper.linkWanted()]).toEqual([[], true]);
    /* Another machine holds a copy that finished: each renewal now rests on an answer at the company's link. */
    said.needed = true;
    await stepUntil(() => p.probes.length > 3);
    const before = renewals();
    await stepUntil(() => renewals() > before + 2);
    expect(keeper.mode()).toBe('lead');
    /* Nobody answers at the link, and the relay says the name is free: nothing new is renewed. (Its word that this
       machine's client still holds the name would renew it, #2449.) */
    said.link = 'silent';
    said.name = { state: 'empty', client: OWN_CLIENT, generation: 7 };
    await step(1_200);
    const stopped = renewals();
    await step(2_000);
    expect(renewals()).toBe(stopped);
    /* Another machine answers there: the lease ends at once, and the link's client stops with it. */
    said.link = 'other';
    await stepUntil(() => lease.calls.some(call => call.method === 'fence'));
    await stepUntil(() => keeper.mode() === 'read');
    expect(lines.some(line => line.includes('The lease ended (another machine answers at the link)'))).toBe(true);
    expect(keeper.linkWanted()).toBe(false);
    expect(keeper.beats().own().stance.kind).toBe('idle');
    /* The name is another client's now: this machine follows, and takes no term again. */
    const taken = lease.calls.filter(call => call.method === 'take').length;
    said.name = { state: 'held', client: linkClientId('acme', 'b0'.repeat(16)), generation: 8 };
    await stepUntil(() => p.did.includes('follow'));
    expect([lease.calls.filter(call => call.method === 'take').length, keeper.linkWanted()]).toEqual([taken, false]);
  });

  it.for(['silent', 'stalls'] as const)("leads on under the same term, with its sessions, while the link is %s and the relay says this machine's client holds the name, with no copy named (#2449)", async (cut, { signal }) => {
    const c = await company();
    const clock = { wall: Date.now(), mono: 0 };
    const now = () => ({ ...clock });
    const said = { needed: false, link: 'self' as 'self' | 'other' | 'silent' | 'stalls', name: { state: 'held', client: OWN_CLIENT, generation: 7 } as Name };
    const p = proving(now, said);
    const probe = p.proofs.probe;
    p.proofs.probe = async (nonce, link) => {
      await new Promise<void>(resolve => setImmediate(resolve));
      return probe(nonce, link);
    };
    const lease = fakeLease();
    const ports = { front: 0, linkHttp: 0, linkTls: 0, peer: 0, peerApp: 0 };
    const { keeper, lines } = await keeperBeside(c, await listening(c.app), folder(), { lease, now, proofs: p.proofs, ports });
    await waitForState(() => Boolean(keeper['ownLink']()));
    const step = async (ms = 20) => {
      clock.wall += ms;
      clock.mono += ms;
      vi.setSystemTime(clock.wall);
      await keeper['readNeeded']();
      if (said.needed) {
        /* A tick whose question at the link stalls is not waited for, as the keeper's own ticker does not wait for it:
           the probe gives it up only once its time, which this test's time does not reach, is up. */
        const ticking = keeper['holder'].standing() ? keeper['leaseProofs']!.tick() : keeper['reentry']!.tick();
        await (said.link === 'stalls' ? new Promise<void>(resolve => setImmediate(resolve)) : ticking);
      }
      await keeper['holder'].tick();
      keeper['giveWord']();
    };
    const stepUntil = (check: () => boolean) => waitForState(async () => { signal.throwIfAborted(); await step(); return check(); });
    const renewals = () => lease.calls.filter(call => call.method === 'renew').length;
    const fences = () => lease.calls.filter(call => call.method === 'fence').length;
    await stepUntil(() => keeper.mode() === 'lead' && renewals() > 3);
    said.needed = true;
    await stepUntil(() => p.probes.length > 3);
    const term = keeper.term();
    /* The link's tunnel is cut, or stalls, while the relay keeps the session it held and says so: the lease goes on,
       under the same term, and its sessions with it, for longer than a lease would last on the link alone. */
    said.link = cut;
    const before = renewals();
    for (let ms = 0; ms < 3 * LEASE_MS; ms += 1_000) await step(1_000);
    expect([keeper.mode(), keeper.term(), fences(), renewals() > before + 3]).toEqual(['lead', term, 0, true]);
    expect(lines.filter(line => line.startsWith('The lease ended') || line.includes('missing proof'))).toEqual([]);
    /* The relay lets the name go: nothing renews the lease any more, and it ends within a lease, as before. */
    said.name = { state: 'empty', client: OWN_CLIENT, generation: 7 };
    for (let ms = 0; ms < LEASE_MS + 2_000; ms += 1_000) await step(1_000);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });

  it("comes back in through the relay's window, on a registration of its own", async () => {
    const c = await company();
    const { now, step, stepUntil } = steppedClock();
    /* A keeper that starts with a finished copy elsewhere, its copy silent: the name is free, and its own client made
       the last registration, at 7. */
    const said = { needed: true, link: 'silent' as 'self' | 'other' | 'silent', name: { state: 'empty', client: OWN_CLIENT, generation: 7 } as Name };
    const p = proving(now, said);
    const lease = fakeLease();
    const { keeper } = await keeperBeside(c, await listening(c.app), folder(), { lease, now, proofs: p.proofs, ...STEPPED });
    const takes = () => lease.calls.filter(call => call.method === 'take');
    /* It takes no term on its own word, and holds no name, until the name was free long enough. */
    await step(6_000);
    expect([takes(), keeper.linkWanted(), keeper.mode()]).toEqual([[], false, 'read']);
    await stepUntil(() => keeper.linkWanted());
    expect(now().mono).toBeGreaterThanOrEqual(12_000);
    expect(takes()).toEqual([]);
    /* Its own client holds the name at 8: that is its proof, and it leads under the next term. */
    said.name = { state: 'held', client: OWN_CLIENT, generation: 8 };
    said.link = 'self';
    await stepUntil(() => takes().length === 1);
    expect(takes()[0]!.args[3]).toEqual({ number: 1, machine: MACHINE_ID, split: false });
    await stepUntil(() => keeper.mode() === 'lead');
    expect([keeper.linkWanted(), p.did]).toEqual([true, []]);
  });

  it('holds no name on the word of an earlier way in, once a switch took the name away', async () => {
    const c = await company();
    const { now, stepUntil } = steppedClock();
    const said = { needed: true, link: 'silent' as 'self' | 'other' | 'silent', name: { state: 'empty', client: OWN_CLIENT, generation: 7 } as Name };
    const p = proving(now, said);
    let parts: HandingParts | undefined;
    const handing = (given: HandingParts) => ((parts = given), { start: async () => undefined, stop: async () => undefined, holds: () => false });
    const { keeper } = await keeperBeside(c, await listening(c.app), folder(), { lease: fakeLease(), now, proofs: p.proofs, handing, ...STEPPED });
    /* The way back in takes the name, with no lease standing yet. */
    await stepUntil(() => keeper.linkWanted());
    expect(keeper.mode()).toBe('read');
    /* A planned switch stops the link, and the server stays after all: the link may run again, and the way back in
       takes the name anew by itself. */
    await parts!.tunnel.stop();
    expect(keeper.linkWanted()).toBe(false);
    parts!.tunnel.start();
    expect(keeper.linkWanted()).toBe(false);
    await stepUntil(() => keeper.linkWanted());
  });

  it('holds no name before it knows whether its lease takes a proof', async () => {
    const c = await company();
    const { now, step } = steppedClock();
    const said = { needed: true, link: 'silent' as 'self' | 'other' | 'silent', name: { state: 'empty', client: OWN_CLIENT, generation: 7 } as Name };
    const p = proving(now, said);
    /* Its database cannot be asked yet, as while it recovers: whether another machine holds a finished copy is not known. */
    p.proofs.needed = async () => Promise.reject(new Error('the database is starting up'));
    const lease = fakeLease();
    const { keeper } = await keeperBeside(c, await listening(c.app), folder(), { lease, now, proofs: p.proofs, ...STEPPED });
    await step(6_000);
    /* It takes no lease on a guess, and its link's client does not run either: a keeper with no lease holds no name. */
    expect([lease.calls.filter(call => call.method === 'take'), keeper.linkWanted(), keeper.mode()]).toEqual([[], false, 'read']);
  });

  /* The leader's Postgres as far as the sync controller asks it, with one copy listed or none. */
  function syncCatalog(copy: { machine: string; networkId: string } | null) {
    const state = { setting: null as string | null, pulses: 0, listed: copy !== null };
    const name = copy ? `copy_${copy.networkId.slice(0, 16)}_1` : '';
    const catalog: SyncCatalog = {
      machines: async () => (copy && state.listed ? [{ machine: copy.machine, networkId: copy.networkId, number: 2, copyName: name, ready: false }] : []),
      replication: async () => [],
      setting: async () => state.setting,
      position: async () => '0/3000000',
      oldestWaitMs: async () => null,
      set: async chosen => void (state.setting = chosen),
      clear: async () => void (state.setting = null),
      checkpoint: async () => undefined,
      pulse: async () => void (state.pulses += 1),
      moveTarget: async () => null,
    };
    return { state, catalog };
  }

  it('leads under the flag its sync controller gives, and says how its copies do', async () => {
    const c = await company(false);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    const { catalog, state } = syncCatalog(null);
    const lease = fakeLease();
    const { keeper, controlDir } = await keeperBeside(c, target, folder(), { lease, sync: { catalog, relay: new Relay(relay.url), everyMs: 20 } });
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    /* Alone, as the controller found it: no copy, nothing to tell the relay, no pulse. */
    expect(lease.calls.find(call => call.method === 'take')!.args[2]).toBe('alone');
    keeper['giveWord']();
    await waitForState(() => readKeeperState(controlDir)?.copies !== undefined);
    expect(readKeeperState(controlDir)).toMatchObject({ mode: 'lead', copies: [] });
    expect(state.pulses).toBe(0);
    expect(relay.calls.some(call => call.includes('/sync'))).toBe(false);
  });

  it('drops at its next sweep the slot of a broken-off table that a copy named to its app, and keeps the one nobody named', async () => {
    const c = await company(false);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    const { catalog } = syncCatalog(null);
    const [broken, other] = ['pg_16500_sync_16384_7300000000000000000', 'pg_16500_sync_16390_7300000000000000000'];
    /* The leader's Postgres as far as the sweep asks it: two slots of tables' first copies that nobody reads. */
    const slots = [broken, other];
    const dropped: string[] = [];
    const sql: Sql = {
      query: async <R>(text: string, params: unknown[] = []) => {
        if (text.includes('FROM pg_replication_slots')) return { rows: slots.map(name => ({ name, active: false, pid: null, copying: false })) as R[] };
        if (text.includes('pg_drop_replication_slot')) {
          dropped.push(String(params[0]));
          slots.splice(slots.indexOf(String(params[0])), 1);
        }
        return { rows: [] as R[] };
      },
    };
    const { keeper } = await keeperBeside(c, target, folder(), { lease: fakeLease(), sync: { catalog, relay: new Relay(relay.url), everyMs: 20, slots: { sql, diskFree: () => null, everyMs: 20 } } });
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    c.app.ctx.leftSlots.say('cccccccc-0000-4000-8000-00000000000c', [broken]);
    await networkRound(keeper);
    await keeper['keepSlots']();
    await waitForState(() => dropped.length > 0);
    expect(dropped).toEqual([broken]);
    expect(slots).toEqual([other]);
  });

  it('stops its link when its lease ends with a copy listed, and starts it again to tell the relay', async () => {
    const c = await company(true);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    relay.bindings.set('acme', { key: 'k'.repeat(32) });
    relay.register('acme', `acme-${MACHINE_ID.slice(0, 8)}-link`);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog, state } = syncCatalog(copy);
    /* Clocks the test moves, so a lease runs out when the test says so. */
    const clock = { wall: Date.now(), mono: 1_000_000 };
    const renews = { hold: true };
    const lease = fakeLease({ othersHoldData: true, renew: async () => renews.hold });
    let started = 0;
    const { keeper, lines } = await keeperBeside(c, target, folder(), {
      lease, now: () => ({ ...clock }),
      clientFor: () => (started++, { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
      sync: { catalog, relay: new Relay(relay.url), everyMs: 20, routeEveryMs: 0, linkPauseMs: 400 },
    });
    /* Another machine holds the data: it leads only once the relay stored that this one alone has the latest changes. */
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    expect(relay.syncs.get('acme')).toMatchObject({ state: 'off' });
    expect(lease.calls.find(call => call.method === 'take')!.args[2]).toBe('relay_off');
    await tunnelRound(keeper);
    await waitForState(() => started === 1);
    await keeper['sync']!.look();
    await waitForState(() => state.pulses > 0);

    /* Its renewals stop holding, and ten seconds pass: the lease ends. */
    renews.hold = false;
    clock.wall += 11_000;
    clock.mono += 11_000;
    await leaseRound(keeper);
    await waitForState(() => lines.some(line => line.startsWith('The lease ended')));
    expect(keeper.mode()).toBe('read');
    /* The link's frpc is stopped, so the company's name is free, and comes back by itself a moment later. */
    await tunnelRound(keeper);
    await waitForState(() => lines.includes('No public link: the tunnel waits.'));
    renews.hold = true;
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    advance(400);
    await tunnelRound(keeper);
    await waitForState(() => started === 2);
  });

  it('keeps its link when its lease ends while no other machine holds a copy that finished', async () => {
    const c = await company(true);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    relay.bindings.set('acme', { key: 'k'.repeat(32) });
    relay.register('acme', `acme-${MACHINE_ID.slice(0, 8)}-link`);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    /* The copy is listed and still being made: nobody but this machine could lead. */
    const { catalog } = syncCatalog(copy);
    const clock = { wall: Date.now(), mono: 1_000_000 };
    const renews = { hold: true };
    const lease = fakeLease({ othersHoldData: true, renew: async () => renews.hold });
    let started = 0;
    const { keeper, lines } = await keeperBeside(c, target, folder(), {
      lease, now: () => ({ ...clock }),
      clientFor: () => (started++, { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
      sync: { catalog, relay: new Relay(relay.url), everyMs: 20, routeEveryMs: 0, linkPauseMs: 30_000 },
      proofs: {
        needed: async () => false,
        others: async () => [],
        probe: async () => null,
        ownTerm: async () => null,
        poll: async () => { throw new Error('no machine needs the relay to come back in here'); },
        follow: async () => undefined,
      },
    });
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    await tunnelRound(keeper);
    await waitForState(() => started === 1);

    /* Its disk holds every renewal back for ten seconds: the lease ends, and the link the company is reached by stays. */
    renews.hold = false;
    clock.wall += 11_000;
    clock.mono += 11_000;
    await leaseRound(keeper);
    await waitForState(() => lines.some(line => line.startsWith('The lease ended')));
    expect(keeper.linkWanted()).toBe(true);
    renews.hold = true;
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    expect([keeper.linkWanted(), started, lines.includes('No public link: the tunnel waits.')]).toEqual([true, 1, false]);
  });

  /* A keeper whose lease takes proofs once the test says a copy finished, beside a relay where its own client holds the
     company's name: its database stands under the last term it took, and it asks the relay as the keeper's start does. */
  async function besideItsName() {
    const c = await company(true);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    relay.bindings.set('acme', { key: 'k'.repeat(32) });
    relay.register('acme', OWN_CLIENT);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog } = syncCatalog(copy);
    const renews = { hold: true };
    const lease = fakeLease({ othersHoldData: true, renew: async () => renews.hold });
    const database = { term: null as Term | null };
    const take = lease.take;
    lease.take = async (...args) => (database.term = await take(...args));
    const said = { needed: false };
    const followed: string[] = [];
    const asked = new Relay(relay.url);
    let started = 0;
    const { keeper, lines, controlDir } = await keeperBeside(c, target, folder(), {
      lease,
      clientFor: () => (started++, { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
      sync: { catalog, relay: new Relay(relay.url), everyMs: 20, routeEveryMs: 0 },
      proofs: {
        needed: async () => said.needed,
        others: async () => [],
        probe: async nonce => ({ machine: MACHINE_ID, nonce }),
        ownTerm: async () => database.term,
        poll: async link => {
          const sent = { wall: Date.now(), mono: performance.now() };
          const [route, health] = await Promise.all([asked.route(link.name, link.key, 2000), asked.health(2000)]);
          return { sent, replied: performance.now(), route, health: { up: health.up, relayStarted: health.relayStarted } };
        },
        follow: async () => void followed.push('follow'),
      },
    });
    /* It leads, its link's client runs, its sync controller saw the name its own, and then the copy finished. */
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    await tunnelRound(keeper);
    await waitForState(() => started === 1);
    await keeper['sync']!.look();
    said.needed = true;
    for (let round = 0; round < 3; round++) {
      advance(400);
      await leaseRound(keeper);
    }
    expect(keeper.mode()).toBe('lead');
    /* Its disk holds every renewal back, and a tick comes eleven seconds late: the lease ends. */
    renews.hold = false;
    advance(11_000);
    await leaseRound(keeper);
    await waitForState(() => lines.some(line => line.startsWith('The lease ended')));
    /* It says its app is on the way back, as no other machine can lead while its client holds the name. */
    expect(readKeeperState(controlDir)).toMatchObject({ mode: 'read', rejoin: true });
    renews.hold = true;
    return { c, relay, lease, keeper, lines, database, followed, controlDir, started: () => started };
  }

  it("keeps its link when the same machine takes the next term on the name it held, and its old term's writes stay cut off", async () => {
    const { lease, keeper, lines, database, followed, started } = await besideItsName();
    /* The name is as it held it: the link's client runs on, and nothing is said of a link that waits. */
    expect(keeper.linkWanted()).toBe(true);
    await tunnelRound(keeper);
    const ended = lease.calls.length;
    const before = database.term!;
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    await tunnelRound(keeper);
    expect([started(), keeper.linkWanted(), followed]).toEqual([1, true, []]);
    expect(lines.filter(line => line.includes('No public link') || line.includes('Stopping the public link'))).toEqual([]);
    /* The next term, of this machine, taken through the store, which ends what the old term had open first. */
    const takes = lease.calls.slice(ended).filter(call => call.method === 'take');
    expect(takes.map(call => call.args[3])).toEqual([{ number: before.number + 1, machine: MACHINE_ID, split: false }]);
    expect(lease.calls.slice(0, ended).map(call => call.method)).toContain('fence');
    expect(keeper.term()).toEqual({ number: before.number + 1, machine: MACHINE_ID, split: false });
  });

  it('stops its link and follows when another machine registered the name between the two terms', async () => {
    const { relay, lease, keeper, followed, controlDir } = await besideItsName();
    relay.drop('acme');
    expect(relay.register('acme', linkClientId('acme', 'b0'.repeat(16)))).toMatchObject({ ok: true, generation: 2 });
    const takes = lease.calls.filter(call => call.method === 'take').length;
    await waitForState(async () => {
      advance(400);
      await leaseRound(keeper);
      return followed.length > 0;
    });
    expect([keeper.linkWanted(), keeper.mode(), lease.calls.filter(call => call.method === 'take').length]).toEqual([false, 'read', takes]);
    /* Its app hears before the keeper goes that it is not on the way back, and lets its sockets go. */
    expect(readKeeperState(controlDir)).toMatchObject({ mode: 'read' });
    expect(readKeeperState(controlDir)?.rejoin).toBeUndefined();
  });

  it('stops its link when its own client registered the name again, and takes no term on that', async () => {
    const { relay, lease, keeper, lines } = await besideItsName();
    relay.drop('acme');
    relay.register('acme', OWN_CLIENT);
    const takes = lease.calls.filter(call => call.method === 'take').length;
    await waitForState(async () => {
      advance(400);
      await leaseRound(keeper);
      return !keeper.linkWanted();
    });
    expect(lines).toContain("The company's name is not as this machine held it, or no new term came in time: its link client stops, and it comes back in as before.");
    expect(lease.calls.filter(call => call.method === 'take').length).toBe(takes);
  });

  it('never leads alone while its controller says a copy is listed and the relay cannot be told', async () => {
    const c = await company(true);
    const target = await listening(c.app);
    const relay = await fakeRelay();
    /* The relay knows no such link: nothing can be stored there. */
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog, state } = syncCatalog(copy);
    const lease = fakeLease({ othersHoldData: true });
    const { keeper, lines } = await keeperBeside(c, target, folder(), { lease, guardEveryMs: 50, sync: { catalog, relay: new Relay(relay.url), everyMs: 20, routeEveryMs: 0 } });
    await waitForState(() => lines.some(line => line.startsWith('Could not tell hornhoof.org which machine holds the latest changes')));
    expect(keeper.mode()).toBe('read');
    expect(lease.calls.some(call => call.method === 'take')).toBe(false);
    /* The copy is gone again: this machine is alone, and leads. */
    state.listed = false;
    lease.othersHold(false);
    await leaseUntil(keeper, () => keeper.mode() === 'lead');
    expect(lease.calls.find(call => call.method === 'take')!.args[2]).toBe('alone');
  });

  it('keeps mode and the word to the app on lead through four-second relay hiccups every six minutes', async ({ signal }) => {
    const c = await company(true);
    const target = await listening(c.app);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog } = syncCatalog(copy);
    const clock = { wall: Date.now(), mono: 0 };
    const ownClient = `acme-${MACHINE_ID.slice(0, 8)}-link`;
    let syncRecord = { state: 'off' as 'on' | 'off', copy: null as string | null, epoch: 0, generation: 1, at: null as number | null };
    let unknownReads = 0;
    const relayClient: NonNullable<KeeperOptions['sync']>['relay'] = {
      route: async () => {
        const elapsed = clock.mono;
        if ((elapsed >= 357_000 && elapsed < 361_000) || (elapsed >= 717_000 && elapsed < 721_000)) {
          unknownReads += 1;
          return { known: false, why: 'unreachable' };
        }
        return { known: true, state: 'held', client: ownClient, since: 1, generation: 1, relayStarted: 100, evictionBound: 30, sync: syncRecord };
      },
      setSync: async (_name, _key, post) => {
        syncRecord = { state: post.state, copy: post.copy, epoch: post.epoch, generation: post.generation, at: Math.floor(Date.now() / 1000) };
        return { stored: true, sync: syncRecord };
      },
    };
    const { keeper, controlDir } = await keeperBeside(c, target, folder(), {
      lease: fakeLease({ othersHoldData: true }),
      now: () => ({ ...clock }),
      throughput: { start: ignore, stop: ignore, best: () => ({}) },
      everyMs: 3000,
      linkEveryMs: 3000,
      peerEveryMs: 3000,
      beatEveryMs: 60_000,
      guardEveryMs: 60_000,
      copies: { everyMs: 60_000 },
      sync: { catalog, relay: relayClient, everyMs: 1000, routeEveryMs: 1000, linkPauseMs: 30_000 },
    });
    /* Drive the lease, controller and word directly. Advancing every interval would also reread the unchanged
       database hundreds of times. Quiet steps keep the original three-second lease cadence. */
    const step = async (ms: number) => {
      signal.throwIfAborted();
      clock.wall += ms;
      clock.mono += ms;
      advance(ms);
      await keeper['sync']!.look();
      await keeper['holder'].look();
      await keeper['holder'].tick();
      keeper['giveWord']();
    };
    while (!(keeper.mode() === 'lead' && readKeeperState(controlDir)?.mode === 'lead')) await step(1000);

    const modes: string[] = [];
    for (const windowStartMs of [355_000, 715_000]) {
      while (clock.mono < windowStartMs) await step(Math.min(3000, windowStartMs - clock.mono));
      for (let second = 0; second < 12; second++) {
        await step(1000);
        modes.push(`${Math.round(clock.mono / 1000)}s:${keeper.mode()}/${readKeeperState(controlDir)?.mode}`);
      }
    }
    expect(clock.mono).toBe(727_000);
    expect(unknownReads).toBeGreaterThanOrEqual(8);
    expect(modes.filter(entry => entry.includes('read'))).toEqual([]);
  });

  it('keeps the list of revoked certificates where only the keeper reads it', async () => {
    const c = await company();
    const { keeper, dir } = await keeperBeside(c, await listening(c.app));
    await keeper.peerPorts();
    expect(existsSync(join(dir, CRL_FILE))).toBe(true);
    expect(statSync(join(dir, CRL_FILE)).mode & 0o777).toBe(0o600);
  });

  async function relaySilenceStand(silent: (elapsedMs: number) => boolean) {
    const c = await company(true);
    const target = await listening(c.app);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog } = syncCatalog(copy);
    const failOnce = { on: false };
    const db = new Proxy(c.db, {
      get: (obj, prop, receiver) => {
        if (prop !== 'select') return Reflect.get(obj, prop, receiver) as unknown;
        return (...args: unknown[]) => {
          const query = (obj.select as (...a: unknown[]) => { from: (table: unknown) => unknown })(...args);
          return new Proxy(query, {
            get: (q, name, qReceiver) =>
              name !== 'from'
                ? (Reflect.get(q, name, qReceiver) as unknown)
                : (table: unknown) => {
                    if (failOnce.on && table === publicLinks) {
                      failOnce.on = false;
                      throw new Error('statement timeout');
                    }
                    return q.from(table);
                  },
          });
        };
      },
    }) as Db;

    const startMono = performance.now();
    const ownClient = `acme-${MACHINE_ID.slice(0, 8)}-link`;
    let syncRecord = { state: 'off' as 'on' | 'off', copy: null as string | null, epoch: 0, generation: 1, at: null as number | null };
    let silentReads = 0;
    const relayClient: SyncControllerOptions['relay'] = {
      route: async () => {
        if (silent(performance.now() - startMono)) {
          silentReads += 1;
          return { known: false, why: 'unreachable' };
        }
        return { known: true, state: 'held', client: ownClient, since: 1, generation: 1, relayStarted: 100, evictionBound: 30, sync: syncRecord };
      },
      setSync: async (_name, _key, post) => {
        syncRecord = { state: post.state, copy: post.copy, epoch: post.epoch, generation: post.generation, at: Math.floor(Date.now() / 1000) };
        return { stored: true, sync: syncRecord };
      },
    };
    let linkStarts = 0;
    const { keeper, lines, offered, round } = await keeperBeside({ ...c, db }, target, folder(), {
      lease: fakeLease({ othersHoldData: true }),
      now: () => ({ wall: Date.now(), mono: performance.now() }),
      throughput: { start: ignore, stop: ignore, best: () => ({}) },
      everyMs: 3000,
      linkEveryMs: 3000,
      peerEveryMs: 60_000,
      beatEveryMs: 60_000,
      guardEveryMs: 60_000,
      copies: { everyMs: 60_000 },
      clientFor: () => (linkStarts++, { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
      sync: { catalog, relay: relayClient, everyMs: 3000, routeEveryMs: 0 },
    });
    /* Healthy gaps only need lease renewals. Observe the full keeper in and just after each relay outage, and at
       the requested endpoint, retaining settings failures and tunnel transitions without idle database polling. */
    const move = async (ms: number) => {
      while (ms > 0) {
        const before = performance.now() - startMono;
        const by = Math.min(3000, ms);
        advance(by);
        await leaseRound(keeper);
        ms -= by;
        if (ms === 0 || silent(before) || silent(performance.now() - startMono)) await round();
      }
    };
    const stepUntil = async (stepMs: number, check: () => boolean) => {
      await waitForState(async () => { if (check()) return true; await move(stepMs); return check(); });
    };
    return { c, keeper, lines, offered, failOnce, startMono, linkStarts: () => linkStarts, silentReads: () => silentReads, stepUntil, move };
  }

  it('keeps the leader link and peer tunnel running through six-minute hiccups on virtual clocks, and says why when the link goes', async () => {
    /* Every six virtual minutes the path through hornhoof.org gives no answer for four seconds. */
    const { c, keeper, lines, offered, failOnce, startMono, linkStarts, stepUntil, move } = await relaySilenceStand(
      elapsed => (elapsed >= 357_000 && elapsed < 361_000) || (elapsed >= 717_000 && elapsed < 721_000),
    );
    await stepUntil(3000, () => keeper.mode() === 'lead' && offered.length === 1 && linkStarts() === 1);

    /* Six virtual minutes in: the relay hiccup drops neither tunnel, and restarts neither frpc. */
    const toSixMin = 360_000 - (performance.now() - startMono);
    await move(toSixMin + 6_000);
    expect(keeper.mode()).toBe('lead');
    expect([offered.length, linkStarts()]).toEqual([1, 1]);
    expect(lines).not.toContain('No public link: this machine is not offered to its peers through it.');

    /* Twelve virtual minutes in, with a failed settings read at the same mark: ownLink stays known, so leading resumes
       as soon as the relay answers again, and the peer tunnel still never restarts. */
    const toBeforeTwelveMin = 719_500 - (performance.now() - startMono);
    await move(toBeforeTwelveMin);
    failOnce.on = true;
    await move(4_000);
    expect(keeper.mode()).toBe('lead');
    expect([offered.length, linkStarts()]).toEqual([1, 1]);
    expect(lines).not.toContain('No public link: this machine is not offered to its peers through it.');

    /* When the link goes for good, the keeper says why before stopping each tunnel. */
    await c.db.delete(publicLinks);
    await stepUntil(3000, () => lines.includes('No public link: the tunnel waits.') && lines.includes('No public link: this machine is not offered to its peers through it.'));
    const linkWhyAt = lines.indexOf('Stopping the public link: the database holds no public link.');
    const peerWhyAt = lines.indexOf('Stopping the peer tunnel: the database holds no public link.');
    expect(linkWhyAt).toBeGreaterThanOrEqual(0);
    expect(linkWhyAt).toBeLessThan(lines.indexOf('No public link: the tunnel waits.'));
    expect(peerWhyAt).toBeGreaterThanOrEqual(0);
    expect(peerWhyAt).toBeLessThan(lines.indexOf('No public link: this machine is not offered to its peers through it.'));

    await keeper.stop();
  });

  it('holds the peer tunnel through one empty read during a one-second relay silence, and says why when the link goes', async () => {
    let silenceFrom = Number.POSITIVE_INFINITY;
    const { c, keeper, lines, offered, failOnce, startMono, linkStarts, silentReads, stepUntil, move } = await relaySilenceStand(
      elapsed => elapsed >= silenceFrom && elapsed < silenceFrom + 1_000,
    );
    await stepUntil(3000, () => offered.length === 1 && linkStarts() === 1);

    /* A one-second relay silence leaves one peer read empty; holdThroughOneEmptyRead keeps the peer frpc running. */
    silenceFrom = performance.now() - startMono + 2_500;
    await move(9_000);
    expect(silentReads()).toBeGreaterThan(0);
    expect([offered.length, linkStarts()]).toEqual([1, 1]);
    expect(lines).not.toContain('No public link: this machine is not offered to its peers through it.');

    /* A single failed settings read keeps the last settings as well, restarting neither tunnel. */
    failOnce.on = true;
    await move(3_000);
    expect([offered.length, linkStarts()]).toEqual([1, 1]);
    expect(lines).not.toContain('No public link: this machine is not offered to its peers through it.');

    /* When the link goes for good, the keeper says why before stopping each tunnel. */
    await c.db.delete(publicLinks);
    await stepUntil(3000, () => lines.includes('No public link: the tunnel waits.') && lines.includes('No public link: this machine is not offered to its peers through it.'));
    const linkWhyAt = lines.indexOf('Stopping the public link: the database holds no public link.');
    const peerWhyAt = lines.indexOf('Stopping the peer tunnel: the database holds no public link.');
    expect(linkWhyAt).toBeGreaterThanOrEqual(0);
    expect(linkWhyAt).toBeLessThan(lines.indexOf('No public link: the tunnel waits.'));
    expect(peerWhyAt).toBeGreaterThanOrEqual(0);
    expect(peerWhyAt).toBeLessThan(lines.indexOf('No public link: this machine is not offered to its peers through it.'));

    await keeper.stop();
  });

  it('offers no peer doors in read mode, stops the public link on the first read after a lease ends, and stops peer doors when leading ends', async () => {
    const c = await company(true);
    await peerSecret(c.db, c.config, 'data', true);
    await peerSecret(c.db, c.config, 'app', true);
    const target = await listening(c.app);
    const copy = { machine: 'cccccccc-0000-4000-8000-00000000000c', networkId: `99bb2233${'2'.repeat(24)}` };
    const { catalog } = syncCatalog(copy);
    const ownClient = `acme-${MACHINE_ID.slice(0, 8)}-link`;
    let syncRecord = { state: 'off' as 'on' | 'off', copy: null as string | null, epoch: 0, generation: 1, at: null as number | null };
    const relayClient: SyncControllerOptions['relay'] = {
      route: async () => ({ known: true, state: 'held', client: ownClient, since: 1, generation: 1, relayStarted: 100, evictionBound: 30, sync: syncRecord }),
      setSync: async (_name, _key, post) => {
        syncRecord = { state: post.state, copy: post.copy, epoch: post.epoch, generation: post.generation, at: Math.floor(Date.now() / 1000) };
        return { stored: true, sync: syncRecord };
      },
    };

    /* A keeper in read mode never offers peer doors through hornhoof.org, even when both peer secrets exist. */
    const reader = await keeperBeside(c, target, folder(), {
      lease: null,
      throughput: { start: ignore, stop: ignore, best: () => ({}) },
      everyMs: 3000,
      linkEveryMs: 3000,
      peerEveryMs: 3000,
      beatEveryMs: 60_000,
      guardEveryMs: 60_000,
    });
    await reader.keeper.peerPorts();
    await leaseStep(9000);
    await tunnelRound(reader.keeper);
    expect(reader.keeper.mode()).toBe('read');
    expect(reader.offered).toEqual([]);
    await reader.keeper.stop();

    /* When a leader's lease ends, its public link stops at the first read, and its peer tunnel stops once read mode holds. */
    const clock = { wall: Date.now(), mono: 1_000_000 };
    const renews = { hold: true };
    const leaderLease = fakeLease({ othersHoldData: true, renew: async () => renews.hold });
    let linkStarts = 0;
    const leader = await keeperBeside(c, target, folder(), {
      lease: leaderLease,
      now: () => ({ ...clock }),
      throughput: { start: ignore, stop: ignore, best: () => ({}) },
      everyMs: 20,
      linkEveryMs: 3000,
      peerEveryMs: 3000,
      beatEveryMs: 60_000,
      guardEveryMs: 60_000,
      copies: { everyMs: 60_000 },
      clientFor: () => (linkStarts++, { program: process.execPath, args: ['-e', 'setInterval(() => {}, 1000)'] }),
      sync: { catalog, relay: relayClient, everyMs: 3000, routeEveryMs: 0, linkPauseMs: 30_000 },
    });
    await leader.keeper.peerPorts();
    await leaseUntil(leader.keeper, () => leader.keeper.mode() === 'lead');
    await tunnelRound(leader.keeper);
    await waitForState(() => leader.offered.length === 1 && linkStarts === 1);

    const kill = vi.spyOn(ChildProcess.prototype, 'kill');
    onTestFinished(() => kill.mockRestore());
    leaderLease.problemsAre(['another machine holds the lease']);
    renews.hold = false;
    clock.wall += 11_000;
    clock.mono += 11_000;
    await leaseRound(leader.keeper);
    expect(leader.keeper.mode()).toBe('read');
    expect(leader.keeper.linkWanted()).toBe(false);
    expect(kill).not.toHaveBeenCalled();

    /* First 3 s read: the public link is told to stop at once, while the peer tunnel holds through one read. */
    advance(3000);
    await tunnelRound(leader.keeper);
    expect(kill).toHaveBeenCalledTimes(1);
    await waitForState(() => leader.lines.includes('No public link: the tunnel waits.'));
    expect(leader.lines).toContain('Stopping the public link while this keeper holds no lease or waits after a lease ended.');

    /* Second 3 s read: sustained read mode stops the peer tunnel as well, saying why first. */
    advance(3000);
    await tunnelRound(leader.keeper);
    expect(kill).toHaveBeenCalledTimes(2);
    await waitForState(() => leader.lines.includes('No public link: this machine is not offered to its peers through it.'));
    const peerWhyAt = leader.lines.indexOf('Stopping the peer tunnel: this keeper no longer leads.');
    expect(peerWhyAt).toBeGreaterThanOrEqual(0);
    expect(peerWhyAt).toBeLessThan(leader.lines.indexOf('No public link: this machine is not offered to its peers through it.'));

    await leader.keeper.stop();
    kill.mockRestore();
  });
});
