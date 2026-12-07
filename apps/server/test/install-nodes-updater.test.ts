import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { testApp } from './helpers.js';
import { SCRIPT, SERVER, install } from './install-script-helpers.js';

const COMMIT = 'c'.repeat(40);
const NODE_DIGEST = `sha256:${'d'.repeat(64)}`;
const UPDATER_DIGEST = `sha256:${'e'.repeat(64)}`;
const NODE = `ghcr.io/invariant0x/hornhoof-node@${NODE_DIGEST}`;
const UPDATER = `ghcr.io/invariant0x/hornhoof-updater@${UPDATER_DIGEST}`;
/* This computer's machine key, and the hash the server knows its own computer by when it runs here. */
const MACHINE = 'a'.repeat(32);
const HOST = createHash('sha256').update(`hornhoof-host:${MACHINE}`).digest('hex');
const ELSEWHERE = 'f'.repeat(64);
const CLAUDE = 'hornhoof-claude-1c07dac4';
const CODEX = 'hornhoof-codex-9f1e2d3c';
/* The updater of the nodes starts with the empty folder this script keeps in its own for it to measure the computer's disk
   through (#2413). */
const START = (home: string) => `docker run --rm -v /var/run/docker.sock:/var/run/docker.sock ${UPDATER} start-nodes ${SERVER} ${UPDATER} ${HOST} ${join(home, 'host-disk')}`;
/* The start as before, with no folder: where Docker cannot give a container the folder. */
const START_BEFORE = `docker run --rm -v /var/run/docker.sock:/var/run/docker.sock ${UPDATER} start-nodes ${SERVER} ${UPDATER} ${HOST}`;
/* Whether Docker gives a container the folder read-only, as start-nodes gives it to the updater. */
const PROBE = (home: string) => `docker run --rm --network none --mount type=bind,source=${join(home, 'host-disk')},target=${join(home, 'host-disk')},readonly --entrypoint true ${UPDATER}`;
const UNMEASURED = 'nothing measures this computer\'s disk';

/* install.sh as a server serves it: the node and updater images of its build, and its own computer. */
function served(hostId = ELSEWHERE, updater = UPDATER): string {
  const file = join(mkdtempSync(join(tmpdir(), 'hh-nodes-updater-')), 'install.sh');
  writeFileSync(file, readFileSync(SCRIPT, 'utf8').replaceAll('__HORNHOOF_NODE_IMAGE__', NODE).replaceAll('__HORNHOOF_UPDATER_IMAGE__', updater)
    .replaceAll('__HORNHOOF_HOST_ID__', hostId));
  return file;
}

/* The installer's folder on a computer that joined before, with its machine key. */
function machine(): string {
  const dir = mkdtempSync(join(tmpdir(), 'hh-machine-'));
  writeFileSync(join(dir, 'machine'), MACHINE);
  return dir;
}

const starts = (calls: string[]) => calls.filter(c => c.includes(' start-nodes '));

describe('install.sh and the updater of the nodes on a computer that is not the server\'s', () => {
  it('starts it after a join, with the Docker socket, on the updater image of the server\'s build, and the empty folder it measures the disk through', () => {
    const home = machine();
    const r = install({ script: served(), env: { HORNHOOF_HOME: home } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([START(home)]);
    expect(statSync(join(home, 'host-disk')).isDirectory()).toBe(true);
    expect(readdirSync(join(home, 'host-disk'))).toEqual([]);
    const nodes = r.calls.map((c, i) => (c.startsWith('docker run -d') ? i : -1)).filter(i => i >= 0);
    expect(nodes).toHaveLength(2);
    expect(r.calls.indexOf(START(home))).toBeGreaterThan(Math.max(...nodes));
    expect(r.out).toContain('Starting the updater of these nodes');
  });

  it('starts it as before, with no measure of the disk, where Docker cannot give a container the folder, and says how to have it measured', () => {
    const home = machine();
    const r = install({ script: served(), env: { HORNHOOF_HOME: home, STUB_HOST_DISK_MOUNT: 'fail' } });
    expect(r.code).toBe(0);
    expect(r.calls).toContain(PROBE(home));
    expect(starts(r.calls)).toEqual([START_BEFORE]);
    expect(r.calls.indexOf(START_BEFORE)).toBeGreaterThan(r.calls.indexOf(PROBE(home)));
    expect(r.out).toContain(`Docker cannot give the updater of these nodes the folder ${join(home, 'host-disk')}, so ${UNMEASURED}`);
    expect(r.out).toContain('then run this command again');
  });

  it('tries it once with the folder where it fails to start for another reason, and says so as before', () => {
    const home = machine();
    const r = install({ script: served(), env: { HORNHOOF_HOME: home, STUB_START_NODES: 'fail' } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([START(home)]);
    expect(r.out).toContain('Could not start the updater of these nodes');
    expect(r.out).not.toContain(UNMEASURED);
  });

  it('starts it when the install line updates the nodes on this machine', () => {
    const home = machine();
    const r = install({ script: served(), args: [], env: { HORNHOOF_HOME: home, STUB_CONTAINERS: `${CLAUDE}=${SERVER}` } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([START(home)]);
  });

  it('keeps the one that runs, so there is one for each server and it is never stopped in the middle of a node', () => {
    const r = install({ script: served(), args: [], env: { HORNHOOF_HOME: machine(), STUB_CONTAINERS: `${CLAUDE}=${SERVER}`, STUB_NODES_UPDATER: 'updater-cid' } });
    expect(r.code).toBe(0);
    expect(r.calls).toContain(`docker ps -q --filter label=hornhoof.updater=nodes --filter label=hornhoof.server=${SERVER}`);
    expect(starts(r.calls)).toEqual([]);
    expect(r.calls.some(c => c.startsWith('docker rm') && c.includes('updater-cid'))).toBe(false);
  });

  it('starts none on the server\'s own computer, where the updater next to the server moves the nodes', () => {
    const r = install({ script: served(HOST), env: { HORNHOOF_HOME: machine() } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([]);
  });

  it('starts none for a server on localhost, which runs on this computer', () => {
    const r = install({ script: served(), env: { HORNHOOF_HOME: machine(), HORNHOOF_SERVER: 'http://localhost:8080' } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([]);
  });

  it('starts none for a build that has no updater image published', () => {
    const r = install({ script: served(ELSEWHERE, 'local'), env: { HORNHOOF_HOME: machine() } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([]);
  });

  it('starts none, and says so, while the server can name its updater image only by its tag', () => {
    const r = install({ script: served(ELSEWHERE, `ghcr.io/invariant0x/hornhoof-updater:${COMMIT}`), env: { HORNHOOF_HOME: machine() } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([]);
    expect(r.out).toContain('only when you run this command again');
  });

  it('removes it with the nodes on --uninstall, and keeps it while the nodes stay', () => {
    const gone = install({ script: served(), args: ['--uninstall'], tty: 'y\nn\n', env: { STUB_CONTAINERS: `${CLAUDE}=${SERVER}`, STUB_NODES_UPDATER: 'updater-cid' } });
    expect(gone.code).toBe(0);
    expect(gone.calls).toContain(`docker ps -aq --filter label=hornhoof.updater=nodes --filter label=hornhoof.server=${SERVER}`);
    expect(gone.calls).toContain('docker rm -f updater-cid');
    const kept = install({ script: served(), args: ['--uninstall'], tty: 'n\n', env: { STUB_CONTAINERS: `${CLAUDE}=${SERVER}`, STUB_NODES_UPDATER: 'updater-cid' } });
    expect(kept.calls.some(c => c.startsWith('docker rm'))).toBe(false);
  });

  it('removes it on --uninstall also when no node of the server is left', () => {
    const r = install({ script: served(), args: ['--uninstall'], env: { STUB_NODES_UPDATER: 'updater-cid' } });
    expect(r.code).toBe(0);
    expect(r.calls).toContain('docker rm -f updater-cid');
  });
});

describe('install.sh and an updater of the nodes from before it measured the computer\'s disk (#2413)', () => {
  /* Hornhoof's install line on this machine after a join, with the updater of the server's nodes running: as docker top shows
     it, as Docker says what it mounts read-only, and with the folder of this script, which holds the machine's key. */
  const again = (env: Record<string, string>, home = machine()) => ({ home, ...install({ script: served(), env: { HORNHOOF_HOME: home, STUB_NODES_UPDATER: 'updater-cid', ...env } }) });
  const STOP = 'docker stop -t 30 updater-cid';
  /* What a run did to containers other than the updater: the nodes it starts, and nothing it stops, removes or starts again. */
  const others = (calls: string[]) => calls.filter(c => /^docker (stop|rm|kill|restart|start|rename|update|run -d)\b/.test(c) && !c.includes('updater-cid'));
  const LATER = 'run this command again later';

  it('replaces it while no installer runs in it, right after docker top shows that, with a stop that waits for it, and the nodes go on', () => {
    const kept = again({});
    const r = again({ STUB_NODES_UPDATER_TOP: 'idle' });
    expect(r.code).toBe(0);
    const top = r.calls.indexOf('docker top updater-cid');
    expect(top).toBeGreaterThan(r.calls.indexOf(PROBE(r.home)));
    expect(r.calls.indexOf(PROBE(r.home))).toBeGreaterThan(0);
    expect(r.calls[top + 1]).toBe(STOP);
    expect(r.calls.filter(c => c.includes('updater-cid') && /^docker (stop|rm|kill|restart|start)\b/.test(c))).toEqual([STOP]);
    expect(starts(r.calls)).toEqual([START(r.home)]);
    expect(r.calls.indexOf(START(r.home))).toBeGreaterThan(top + 1);
    expect(others(r.calls)).toEqual(others(kept.calls));
    expect(others(r.calls).filter(c => c.startsWith('docker run -d'))).toHaveLength(2);
  });

  it.each([
    ['an installer runs in it', 'installer'],
    ['docker top does not answer', 'fail'],
    ['docker top says what this script cannot read', 'garbled'],
  ])('leaves it as it is while %s, and says to run this command again later', (_, top) => {
    const r = again({ STUB_NODES_UPDATER_TOP: top });
    expect(r.code).toBe(0);
    expect(r.calls).toContain('docker top updater-cid');
    expect(r.calls.filter(c => c.includes('updater-cid') && /^docker (stop|rm|kill|restart|start)\b/.test(c))).toEqual([]);
    expect(starts(r.calls)).toEqual([]);
    expect(r.out).toContain(LATER);
  });

  it('leaves it running where Docker cannot give a container the folder, so the machine keeps its updater all along, as it would get one with no folder', () => {
    const r = again({ STUB_NODES_UPDATER_TOP: 'idle', STUB_HOST_DISK_MOUNT: 'fail' });
    expect(r.code).toBe(0);
    expect(r.calls).toContain(PROBE(r.home));
    expect(r.calls.some(c => c.startsWith('docker top') || (c.includes('updater-cid') && /^docker (stop|rm|kill|restart)\b/.test(c)))).toBe(false);
    expect(starts(r.calls)).toEqual([]);
    expect(r.out).toContain(UNMEASURED);
    expect(r.out).not.toContain(LATER);
  });

  it('starts the old one again where the new one fails to start for another reason than the folder, which it does not try without', () => {
    const r = again({ STUB_NODES_UPDATER_TOP: 'idle', STUB_START_NODES: 'fail' });
    expect(r.code).toBe(0);
    expect(r.calls.filter(c => c.includes('updater-cid') && /^docker (stop|rm|kill|restart|start)\b/.test(c))).toEqual([STOP, 'docker start updater-cid']);
    expect(existsSync(join(r.dir, 'started-updater-cid'))).toBe(true);
    expect(existsSync(join(r.dir, 'stopped-updater-cid'))).toBe(false);
    expect(starts(r.calls)).toEqual([START(r.home)]);
    expect(r.out).toContain('Could not start the updater of these nodes');
    expect(r.out).not.toContain(UNMEASURED);
  });

  it('leaves one that measures the disk already, through a folder it mounts read-only, and replaces only one that does not', () => {
    const home = machine();
    const kept = again({ STUB_NODES_UPDATER_TOP: 'idle', STUB_NODES_UPDATER_MOUNTS: join(home, 'host-disk') }, home);
    expect(kept.code).toBe(0);
    expect(kept.calls).toContain('docker inspect --format {{range .Mounts}}{{if and (eq .Type "bind") (not .RW)}}{{println .Destination}}{{end}}{{end}} updater-cid');
    /* Each node this join starts gets a docker stop first, as any start of a node does; the updater gets none. */
    expect(kept.calls.some(c => c.startsWith('docker top') || c === STOP || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(kept.calls)).toEqual([]);
    expect(kept.out).not.toContain(LATER);
    const replaced = again({ STUB_NODES_UPDATER_TOP: 'idle', STUB_NODES_UPDATER_MOUNTS: '/etc/hornhoof' });
    expect(replaced.calls).toContain(STOP);
    expect(starts(replaced.calls)).toEqual([START(replaced.home)]);
  });

  it('leaves the running updater alone when docker inspect fails or when more than one updater container is running', () => {
    const unread = again({ STUB_NODES_UPDATER_TOP: 'idle', STUB_NODES_UPDATER_INSPECT: 'fail' });
    expect(unread.code).toBe(0);
    expect(unread.calls.some(c => c.startsWith('docker top') || c === STOP || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(unread.calls)).toEqual([]);

    const multi = again({ STUB_NODES_UPDATER: 'updater-1\nupdater-2', STUB_NODES_UPDATER_TOP: 'idle' });
    expect(multi.code).toBe(0);
    expect(multi.calls.some(c => c.startsWith('docker top') || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(multi.calls)).toEqual([]);
  });

  it('skips the mount probe without printing UNMEASURED when STATE_DIR or host-disk is non-plain, symlinked, or non-empty, or when the updater image cannot be pulled', () => {
    /* Non-plain HORNHOOF_HOME with spaces falls back to START_BEFORE on fresh install without probing or printing UNMEASURED. */
    const base = machine();
    const spacedHome = join(base, 'my home', '.hornhoof');
    mkdirSync(spacedHome, { recursive: true });
    writeFileSync(join(spacedHome, 'machine'), MACHINE);
    const spaced = install({ script: served(), env: { HORNHOOF_HOME: spacedHome } });
    expect(spaced.code).toBe(0);
    expect(starts(spaced.calls)).toEqual([START_BEFORE]);
    expect(spaced.calls.some(c => c.includes('--entrypoint true'))).toBe(false);
    expect(spaced.out).not.toContain(UNMEASURED);

    /* Symlinked host-disk is refused. */
    const symLeafHome = machine();
    symlinkSync('/', join(symLeafHome, 'host-disk'));
    const symLeaf = again({ STUB_NODES_UPDATER_TOP: 'idle' }, symLeafHome);
    expect(symLeaf.code).toBe(0);
    expect(symLeaf.calls.some(c => c === STOP || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(symLeaf.calls)).toEqual([]);
    expect(symLeaf.out).not.toContain(UNMEASURED);
    rmSync(join(symLeafHome, 'host-disk'), { force: true });

    /* Symlinked STATE_DIR is refused even when its target contains a real host-disk directory. */
    const realTarget = machine();
    mkdirSync(join(realTarget, 'host-disk'));
    const symParentWrap = machine();
    const symStateDir = join(symParentWrap, 'linked-state');
    symlinkSync(realTarget, symStateDir);
    const symState = again({ STUB_NODES_UPDATER_TOP: 'idle' }, symStateDir);
    expect(symState.code).toBe(0);
    expect(symState.calls.some(c => c === STOP || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(symState.calls)).toEqual([]);

    /* Non-empty host-disk is refused so nothing inside STATE_DIR/host-disk is exposed to the updater container. */
    const nonEmptyHome = machine();
    mkdirSync(join(nonEmptyHome, 'host-disk'));
    writeFileSync(join(nonEmptyHome, 'host-disk', 'secret.txt'), 'nope');
    const nonEmpty = again({ STUB_NODES_UPDATER_TOP: 'idle' }, nonEmptyHome);
    expect(nonEmpty.code).toBe(0);
    expect(nonEmpty.calls.some(c => c === STOP || c.includes('--entrypoint true'))).toBe(false);
    expect(starts(nonEmpty.calls)).toEqual([]);

    /* Unpullable updater image does not print Docker file-sharing instructions. */
    const unpullableHome = machine();
    const unpullable = install({ script: served(), env: { HORNHOOF_HOME: unpullableHome, STUB_PULL: 'updater', STUB_START_NODES: 'fail' } });
    expect(unpullable.code).toBe(0);
    expect(unpullable.out).not.toContain(UNMEASURED);
    expect(unpullable.out).toContain('Could not start the updater of these nodes');
  });
});

describe('install.sh as the updater of the nodes runs it', () => {
  const fromUpdater = (env: Record<string, string> = {}) => install({
    script: served(),
    args: [],
    env: { HORNHOOF_FROM_UPDATER: '1', HORNHOOF_NODES_ONLY: `id-of-${CLAUDE}`, HORNHOOF_TTY: '/dev/null', STUB_CONTAINERS: `${CLAUDE}=${SERVER} ${CODEX}=${SERVER}`, ...env },
  });

  it('replaces only the node it names, once it is free, and leaves the other with what it runs', () => {
    const r = fromUpdater({ STUB_REMOVED: CODEX });
    expect(r.code).toBe(0);
    expect(r.calls.some(c => c.startsWith('docker run --rm') && c.includes(`-v ${CLAUDE}:/data:ro`) && c.endsWith(`${NODE} wait-update`))).toBe(true);
    expect(r.calls.some(c => c.startsWith(`docker rm -f ${CLAUDE}-old-`))).toBe(true);
    expect(r.calls.find(c => c.startsWith('docker run -d'))!.endsWith(NODE)).toBe(true);
    expect(r.calls.filter(c => c.includes(CODEX) && !c.startsWith('docker ps'))).toEqual([]);
  });

  it('asks nobody to sign in and starts no updater of its own', () => {
    const r = fromUpdater({ STUB_STATUS: 'needs_login' });
    expect(r.code).toBe(0);
    expect(r.calls.filter(c => c.startsWith('docker exec -it'))).toEqual([]);
    expect(starts(r.calls)).toEqual([]);
    expect(r.calls.some(c => c.includes('hornhoof.updater=nodes'))).toBe(false);
  });

  it('keeps what a Mac told the node it replaces, which it cannot see from its container', () => {
    const r = fromUpdater({ STUB_NODE_ENV: 'PATH=/usr/bin\\nHORNHOOF_HOST_CPU=Apple M2 Pro\\nHORNHOOF_HOST_MEMORY=17179869184\\n' });
    expect(r.code).toBe(0);
    const run = r.calls.find(c => c.startsWith('docker run -d'))!;
    expect(run).toContain('-e HORNHOOF_HOST_CPU=Apple M2 Pro -e HORNHOOF_HOST_MEMORY=17179869184 ');
    expect(run).not.toContain('PATH=');
  });

  it('leaves the node as it is when it cannot learn when the node is free', () => {
    const r = fromUpdater({ STUB_WAIT_UPDATE: '1' });
    expect(r.code).toBe(1);
    expect(r.calls.some(c => c.startsWith('docker rm'))).toBe(false);
  });
});

describe('install.sh a server serves, for the updater of the nodes', () => {
  async function fromServer(env: Record<string, string>): Promise<string> {
    const { app } = await testApp({ HORNHOOF_VERSION: '0.8.4', HORNHOOF_COMMIT: COMMIT, ...env });
    vi.spyOn(app.ctx.updates, 'siblings').mockResolvedValue({ node: NODE_DIGEST, updater: UPDATER_DIGEST });
    const file = join(mkdtempSync(join(tmpdir(), 'hh-served-')), 'install.sh');
    writeFileSync(file, (await app.inject({ url: '/install.sh' })).body);
    return file;
  }

  it('names the updater image of its build by digest, so a computer that joins starts that updater', async () => {
    const home = machine();
    const r = install({ script: await fromServer({ HORNHOOF_HOST_ID: ELSEWHERE }), env: { HORNHOOF_HOME: home } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([START(home)]);
  });

  it('names its own computer, where a join starts none', async () => {
    const r = install({ script: await fromServer({ HORNHOOF_HOST_ID: HOST }), env: { HORNHOOF_HOME: machine() } });
    expect(r.code).toBe(0);
    expect(starts(r.calls)).toEqual([]);
  });
});
