import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeAll, describe, expect, it, onTestFinished } from 'vitest';
import { eventually } from '../../../test-support/eventually.mjs';
import { JQ, killProcessGroup, pidAlive, runUpdater, tempUpdaterDir, updaterSource } from './updater-fixture.js';

const DOCKERFILE = fileURLToPath(new URL('../../updater/Dockerfile', import.meta.url));
const INSTALL = fileURLToPath(new URL('../../../scripts/install.sh', import.meta.url));

const SERVER = 'https://hornhoof.example.test';
const HOST = 'a'.repeat(64);
const SERVER_HOST = 'f'.repeat(64);
const NODE = 'ghcr.io/invariant0x/hornhoof-node';
const UPDATER = 'ghcr.io/invariant0x/hornhoof-updater';
const OLD_NODE = `${NODE}@sha256:${'1'.repeat(64)}`;
const NEW_NODE = `${NODE}@sha256:${'2'.repeat(64)}`;
const SELF = `${UPDATER}@sha256:${'3'.repeat(64)}`;
const NEXT = `${UPDATER}@sha256:${'4'.repeat(64)}`;
const PLAN_A = '1c07dac4-c52e-48b4-b316-81c19de61bd7';
const PLAN_B = '9f1e2d3c-0000-4000-8000-000000000002';
const PLAN_C = '22222222-0000-4000-8000-000000000003';
const CLAUDE = 'hornhoof-claude-1c07dac4';
const CODEX = 'hornhoof-codex-9f1e2d3c';
const KIMI = 'hornhoof-kimi-22222222';
/* Two nodes on the build before, and one on the server's build already. */
const BEHIND = `${CLAUDE}=${PLAN_A}=${OLD_NODE} ${CODEX}=${PLAN_B}=${OLD_NODE} ${KIMI}=${PLAN_C}=${NEW_NODE}`;

type Served = { build?: string; updater?: string | null; host?: string; extra?: string[] };

/* What GET /install.sh answers: the lines install.sh says its build in, and commands, which nothing may ever run. */
function serve(dir: string, { build = NEW_NODE, updater = SELF, host = SERVER_HOST, extra = [] }: Served): string {
  const file = join(dir, 'served.sh');
  writeFileSync(file, [
    '#!/usr/bin/env bash',
    'touch "$STUB_STATE/pwned"',
    'SERVER="${HORNHOOF_SERVER:-https://elsewhere.example.test}"',
    `BUILD_IMAGE="${build}"`,
    ...(updater === null ? [] : [`UPDATER_BUILD="${updater}"`]),
    `SERVER_HOST_ID="${host}"`,
    ...extra,
    'printf \'served installer ran\\n\' >> "$STUB_LOG"',
    '',
  ].join('\n'));
  return file;
}

/* The installer inside the updater image: install.sh's lines with its placeholders, and a record of what it was given. */
function bundled(dir: string): string {
  const file = join(dir, 'bundled.sh');
  writeFileSync(file, [
    '#!/usr/bin/env bash',
    'SERVER="${HORNHOOF_SERVER:-__HORNHOOF_SERVER__}"',
    'BUILD_IMAGE="__HORNHOOF_NODE_IMAGE__"',
    'UPDATER_BUILD="__HORNHOOF_UPDATER_IMAGE__"',
    'SERVER_HOST_ID="__HORNHOOF_HOST_ID__"',
    'printf \'bundled installer SERVER=%s BUILD_IMAGE=%s UPDATER_BUILD=%s SERVER_HOST_ID=%s NODES_ONLY=%s FROM_UPDATER=%s TTY=%s\\n\' "$SERVER" "$BUILD_IMAGE" "$UPDATER_BUILD" "$SERVER_HOST_ID" "${HORNHOOF_NODES_ONLY:-}" "${HORNHOOF_FROM_UPDATER:-}" "${HORNHOOF_TTY:-}" >> "$STUB_LOG"',
    '[ -z "${STUB_INSTALLER_HOLD:-}" ] || { mkfifo "$STUB_STATE/installer-hold"; printf \'%s %s\\n\' "$$" "$PPID" > "$STUB_INSTALLER_HOLD"; read -r _ < "$STUB_STATE/installer-hold"; }',
    '[ -z "${STUB_INSTALLER_FAILS:-}" ] || { echo "Could not start the node." >&2; exit 1; }',
    'echo "Starting the node."',
    '',
  ].join('\n'));
  return file;
}

/* The updater with these arguments, as long as it takes: only the runner's limit for the test ends one that never ends. */
async function updater(args: string[], env: Record<string, string> = {}, served: Served = {}) {
  const dir = tempUpdaterDir('hh-updater-nodes-');
  const log = join(dir, 'stub.log');
  writeFileSync(log, '');
  const { code, out } = await runUpdater(args, {
    TMPDIR: dir,
    HOME: dir,
    STUB_LOG: log,
    STUB_STATE: dir,
    STUB_SERVED: serve(dir, served),
    HORNHOOF_INSTALLER: bundled(dir),
    ...env,
  });
  const calls = existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n').filter(Boolean) : [];
  /* Whatever happens, nothing of what the server served ran. */
  expect(existsSync(join(dir, 'pwned'))).toBe(false);
  expect(calls).not.toContain('served installer ran');
  return { code, out, calls };
}

const look = (env: Record<string, string> = {}, served: Served = {}) => updater(['nodes', SERVER, SELF, HOST, '--once'], { STUB_PLAN_NODES: BEHIND, ...env }, served);
const installers = (calls: string[]) => calls.filter(c => c.startsWith('bundled installer'));
const ran = (plan: string) => `bundled installer SERVER=${SERVER} BUILD_IMAGE=${NEW_NODE} UPDATER_BUILD=${SELF} SERVER_HOST_ID=${SERVER_HOST} NODES_ONLY=${plan} FROM_UPDATER=1 TTY=/dev/null`;
const moves = (calls: string[]) => calls.filter(c => c.startsWith('docker run') && c.includes(' start-nodes '));

describe('updater of a server\'s nodes on another computer', () => {
  beforeAll(() => {
    if (!JQ) throw new Error('The updater tests need jq. Install it (brew install jq on a Mac, apt install jq on Debian or Ubuntu), then run them again.');
  });

  it('replaces each node on another image than the server\'s build through the installer in its own image, side by side', async () => {
    const r = await look();
    expect(r.code).toBe(0);
    expect(r.calls.some(c => c.startsWith('curl') && c.includes(`${SERVER}/install.sh`))).toBe(true);
    expect(r.calls).toContain(`docker ps -a --filter label=hornhoof.subscription --filter label=hornhoof.server=${SERVER} --format {{.Names}} {{.Label "hornhoof.subscription"}}`);
    /* Each installer asks the server, with the node's own key in its volume, to let the node's work end, and replaces only it.
       It goes to the address the updater was started with, not one the server's answer names. */
    expect(installers(r.calls).sort()).toEqual([ran(PLAN_A), ran(PLAN_B)].sort());
    expect(r.out).toContain('Starting the node.');
  });

  it('runs nothing the server serves, also a value that carries a command', async () => {
    const r = await look({}, { build: `${NEW_NODE}$(touch "$STUB_STATE/pwned")`, extra: ['$(touch "$STUB_STATE/pwned")', '`touch "$STUB_STATE/pwned"`'] });
    expect(r.code).toBe(0);
    expect(installers(r.calls)).toEqual([]);
    expect(installers((await look({}, { extra: ['$(touch "$STUB_STATE/pwned")'] })).calls)).toHaveLength(2);
  });

  it.each([
    ['by its tag', `${NODE}:${'c'.repeat(40)}`],
    ['as a local build', 'local'],
    ['in another repository', `ghcr.io/acme/hornhoof-node@sha256:${'2'.repeat(64)}`],
    ['by a digest of another length', `${NODE}@sha256:${'2'.repeat(63)}`],
    ['by a digest with a command after it', `${NEW_NODE};touch /tmp/x`],
  ])('changes nothing when the server names its node image %s', async (_, build) => {
    const r = await look({}, { build });
    expect(r.code).toBe(0);
    expect(installers(r.calls)).toEqual([]);
    expect(moves(r.calls)).toEqual([]);
  });

  it.each([
    ['by its tag', `${UPDATER}:${'c'.repeat(40)}`],
    ['as a local build', 'local'],
    ['in another repository', `ghcr.io/acme/hornhoof-updater@sha256:${'4'.repeat(64)}`],
    ['not at all, as a build from before 0.8.4', null],
  ])('changes nothing when the server names its updater image %s', async (_, updater) => {
    const r = await look({}, { updater });
    expect(r.code).toBe(0);
    expect(installers(r.calls)).toEqual([]);
    expect(moves(r.calls)).toEqual([]);
  });

  it('changes nothing when the server names its own computer in a way no hash is written', async () => {
    const r = await look({}, { host: 'not-a-hash' });
    expect(installers(r.calls)).toEqual([]);
  });

  it('moves itself to the updater image of the server\'s build first, through a helper that outlives it, and replaces no node meanwhile', async () => {
    const r = await look({}, { updater: NEXT });
    expect(r.code).toBe(0);
    const name = `hornhoof-updater-${createHash('sha256').update(SERVER).digest('hex').slice(0, 12)}`;
    expect(moves(r.calls)).toEqual([`docker run -d --rm --name ${name}-move -v /var/run/docker.sock:/var/run/docker.sock ${NEXT} start-nodes ${SERVER} ${NEXT} ${HOST}`]);
    expect(installers(r.calls)).toEqual([]);
    expect(moves((await look({ STUB_PLAN_NODES: `${KIMI}=${PLAN_C}=${NEW_NODE}` }, { updater: NEXT })).calls)).toHaveLength(1);
  });

  it('stays as it is on the updater image of the server\'s build', async () => {
    const r = await look({ STUB_PLAN_NODES: `${KIMI}=${PLAN_C}=${NEW_NODE}` });
    expect(r.code).toBe(0);
    expect(moves(r.calls)).toEqual([]);
  });

  it('leaves the nodes of another server on this computer alone', async () => {
    const r = await look({ STUB_FOREIGN_NODES: CODEX });
    expect(installers(r.calls)).toEqual([ran(PLAN_A)]);
  });

  it('changes nothing when every node runs the server\'s build', async () => {
    const r = await look({ STUB_PLAN_NODES: `${KIMI}=${PLAN_C}=${NEW_NODE}` });
    expect(r.code).toBe(0);
    expect(installers(r.calls)).toEqual([]);
    expect(moves(r.calls)).toEqual([]);
  });

  it('moves the nodes to every build the server names by digest, whatever else the installer it serves says', async () => {
    const r = await look({}, { extra: ['NO_NODE="This build has no live check."'] });
    expect(r.code).toBe(0);
    expect(installers(r.calls).sort()).toEqual([ran(PLAN_A), ran(PLAN_B)].sort());
  });

  it('stands aside on the server\'s own computer, whose own updater moves the nodes', async () => {
    const r = await look({}, { host: HOST, updater: NEXT });
    expect(r.code).toBe(0);
    expect(installers(r.calls)).toEqual([]);
    expect(moves(r.calls)).toEqual([]);
  });

  it('looks again later after the server did not answer', async () => {
    const r = await look({ STUB_SERVED_DOWN: '1' });
    expect(r.code).toBe(2);
    expect(installers(r.calls)).toEqual([]);
    expect(r.out).toContain(`Could not reach ${SERVER}`);
  });

  /* A server it cannot reach is most often one that restarts for its own update, after which its nodes are behind. */
  it.each([
    ['the server did not answer', { STUB_SERVED_DOWN: '1' }, '60'],
    ['an installer failed', { STUB_INSTALLER_FAILS: '1' }, '900'],
    ['it moved the nodes', {}, '300'],
  ])('waits for its next look after %s as long as that asks', async (_, env: Record<string, string>, wait) => {
    const sleeps = join(mkdtempSync(join(tmpdir(), 'hh-updater-sleeps-')), 'sleeps');
    onTestFinished(() => rmSync(dirname(sleeps), { recursive: true, force: true }));
    await updater(['nodes', SERVER, SELF, HOST], { STUB_PLAN_NODES: BEHIND, STUB_SLEEPS: sleeps, ...env });
    expect(readFileSync(sleeps, 'utf8')).toBe(`${wait}\n`);
  });

  it('looks again later after an installer failed, and says what it said', async () => {
    const r = await look({ STUB_INSTALLER_FAILS: '1' });
    expect(r.code).toBe(1);
    expect(r.out).toContain('Could not start the node.');
  });

  it('refuses a server address or an image it cannot take as they are', async () => {
    for (const args of [['nodes', 'https://x.test/"; rm -rf /', SELF, HOST, '--once'], ['nodes', SERVER, 'ubuntu:latest', HOST, '--once'], ['nodes', SERVER, `${UPDATER}:${'c'.repeat(40)}`, HOST, '--once'], ['nodes', SERVER, SELF, 'invalid-host', '--once']]) {
      const r = await updater(args, { STUB_PLAN_NODES: BEHIND });
      expect(r.code).not.toBe(0);
      expect(r.calls.filter(c => c.startsWith('curl') || c.startsWith('docker'))).toEqual([]);
    }
  });

  it('runs the installer its own image carries, which fills in every value the server fills in', async () => {
    expect(readFileSync(DOCKERFILE, 'utf8')).toMatch(/^COPY scripts\/install\.sh \/usr\/local\/share\/hornhoof\/install\.sh$/m);
    const updaterScript = updaterSource();
    expect(updaterScript).toContain('INSTALLER="${HORNHOOF_INSTALLER:-/usr/local/share/hornhoof/install.sh}"');
    const placeholders = [...new Set(readFileSync(INSTALL, 'utf8').match(/__HORNHOOF_[A-Z_]+__/g))];
    expect(placeholders.sort()).toEqual(['__HORNHOOF_HOST_ID__', '__HORNHOOF_NODE_IMAGE__', '__HORNHOOF_SERVER__', '__HORNHOOF_UPDATER_IMAGE__']);
    for (const placeholder of placeholders) expect(updaterScript).toContain(placeholder);
  });
});

describe('updater start-nodes', () => {
  const name = `hornhoof-updater-${createHash('sha256').update(SERVER).digest('hex').slice(0, 12)}`;

  it('starts the one updater of a server\'s nodes, named after the server, with the Docker socket, once the ones before it are gone', async () => {
    const r = await updater(['start-nodes', SERVER, NEXT, HOST], { STUB_NODES_UPDATERS: 'old-1 old-2', STUB_NODES_UPDATER_IMAGE: SELF });
    expect(r.code).toBe(0);
    const run = r.calls.findIndex(c => c.startsWith('docker run -d'));
    expect(r.calls[run]).toBe(`docker run -d --name ${name} --label hornhoof.updater=nodes --label hornhoof.server=${SERVER} --restart unless-stopped -v /var/run/docker.sock:/var/run/docker.sock ${NEXT} nodes ${SERVER} ${NEXT} ${HOST}`);
    expect(r.calls).toContain(`docker ps -aq --filter label=hornhoof.updater=nodes --filter label=hornhoof.server=${SERVER}`);
    for (const old of ['old-1', 'old-2']) expect(r.calls.indexOf(`docker rm -f ${old}`)).toBeLessThan(run);
  });

  it('keeps the one that runs that image already', async () => {
    const r = await updater(['start-nodes', SERVER, NEXT, HOST], { STUB_NODES_UPDATERS: 'old-1', STUB_NODES_UPDATER_IMAGE: NEXT });
    expect(r.code).toBe(0);
    expect(r.calls.filter(c => c.startsWith('docker rm') || c.startsWith('docker run'))).toEqual([]);
  });

  it.each(['ubuntu:latest', `${UPDATER}:${'c'.repeat(40)}`])('starts nothing on an image that is not Hornhoof\'s updater by its digest: %s', async image => {
    const r = await updater(['start-nodes', SERVER, image, HOST], { STUB_NODES_UPDATERS: 'old-1' });
    expect(r.code).not.toBe(0);
    expect(r.calls.filter(c => c.startsWith('docker rm') || c.startsWith('docker run'))).toEqual([]);
  });
});

describe('updater of a server\'s nodes and the computer\'s own disk, on a machine with no server (#2413)', () => {
  const name = `hornhoof-updater-${createHash('sha256').update(SERVER).digest('hex').slice(0, 12)}`;
  /* A path install.sh could give: the empty folder it keeps for the measure, synthetic, as the stub Docker mounts nothing. */
  const FOLDER = '/home/user/.hornhoof/host-disk';
  const FIRST = `docker run -d --name ${name} --label hornhoof.updater=nodes --label hornhoof.server=${SERVER} --restart unless-stopped -v /var/run/docker.sock:/var/run/docker.sock`;
  const runs = (calls: string[]) => calls.filter(c => c.startsWith('docker run -d --name'));
  /* A machine with plan nodes and no server: the folder install.sh keeps for the measure, and the shared volume hornhoof-disk
     every node of the machine mounts at /disk. Its df is the real one, of this machine's disk. */
  const machine = () => {
    const dir = mkdtempSync(join(tmpdir(), 'hh-nodes-host-'));
    onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
    const folder = join(dir, 'host-disk');
    const shared = join(dir, 'disk');
    mkdirSync(folder);
    mkdirSync(shared);
    return { folder, shared, env: { HORNHOOF_HOST_DIR: folder, HORNHOOF_DISK_DIR: shared, HORNHOOF_HOST_DISK_EVERY: '0' } };
  };
  const current = { STUB_PLAN_NODES: `${KIMI}=${PLAN_C}=${NEW_NODE}` };

  it('measures the disk through the folder on each look and writes it into the shared volume, in the form a node takes for measured', async () => {
    const m = machine();
    const r = await look({ ...current, ...m.env });
    expect(r.code).toBe(0);
    /* A node reads this file as measured (apps/node/src/disk/host.ts, apps/node/test/disk-host.test.ts): a time, and whole
       bytes with a total above nothing. */
    const said = JSON.parse(readFileSync(join(m.shared, 'host-disk.json'), 'utf8')) as Record<string, unknown>;
    expect(said).toEqual({ at: expect.stringMatching(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/), total: expect.any(Number), free: expect.any(Number) });
    expect(Number.isSafeInteger(said.total) && (said.total as number) > 0).toBe(true);
    expect(Number.isSafeInteger(said.free) && (said.free as number) >= 0).toBe(true);
    expect(readdirSync(m.shared)).toEqual(['host-disk.json']);
    expect(readdirSync(m.folder)).toEqual([]);
  });

  it('measures nothing on an install from before, started with no folder, whose nodes stay unavailable and are told to run install.sh again, and leaves another updater\'s measure as it is', async () => {
    const empty = machine();
    expect((await look({ ...current, HORNHOOF_DISK_DIR: empty.shared, HORNHOOF_HOST_DISK_EVERY: '0' })).code).toBe(0);
    expect(readdirSync(empty.shared)).toEqual([]);
    const other = machine();
    const measure = JSON.stringify({ at: '2026-12-07T08:00:00Z', total: 500_000_000_000, free: 100_000_000_000 });
    writeFileSync(join(other.shared, 'host-disk.json'), measure);
    for (const folder of [`${other.folder}/..`, `${other.folder}/../host-disk`, `${other.folder},readonly=false`]) {
      expect((await look({ ...current, ...other.env, HORNHOOF_HOST_DIR: folder })).code).toBe(0);
    }
    expect((await look({ ...current, HORNHOOF_DISK_DIR: other.shared, HORNHOOF_HOST_DISK_EVERY: '0' })).code).toBe(0);
    expect(readFileSync(join(other.shared, 'host-disk.json'), 'utf8')).toBe(measure);
    expect(readdirSync(other.shared)).toEqual(['host-disk.json']);
  });

  it('moves itself to the server\'s updater with the folder, so that one measures the disk too', async () => {
    const m = machine();
    const r = await look(m.env, { updater: NEXT });
    expect(r.code).toBe(0);
    expect(moves(r.calls)).toEqual([`docker run -d --rm --name ${name}-move -v /var/run/docker.sock:/var/run/docker.sock ${NEXT} start-nodes ${SERVER} ${NEXT} ${HOST} ${m.folder}`]);
  });

  it('starts with the folder read-only at its own path and the shared volume, so the updater and the nodes share one book', async () => {
    const r = await updater(['start-nodes', SERVER, NEXT, HOST, FOLDER], { STUB_NODES_UPDATERS: 'old-1', STUB_NODES_UPDATER_IMAGE: SELF });
    expect(r.code).toBe(0);
    expect(runs(r.calls)).toEqual([`${FIRST} --mount type=bind,source=${FOLDER},target=${FOLDER},readonly -v hornhoof-disk:/disk -e HORNHOOF_HOST_DIR=${FOLDER} ${NEXT} nodes ${SERVER} ${NEXT} ${HOST}`]);
  });

  it.each([
    '/',
    '/host-disk',
    '/home/user/.hornhoof',
    'home/user/.hornhoof/host-disk',
    '/home/user/.hornhoof/host-disk/',
    '/home/user/.hornhoof/../host-disk',
    '/home/user/./host-disk',
    '/home//host-disk',
    '/home/user files/host-disk',
    '/tmp/host-disk,target=/etc/host-disk',
    `/${'a'.repeat(200)}/host-disk`,
  ])('starts nothing with a folder that is not one install.sh keeps for the measure: %s', async folder => {
    const r = await updater(['start-nodes', SERVER, NEXT, HOST, folder], { STUB_NODES_UPDATERS: 'old-1' });
    expect(r.code).toBe(2);
    expect(r.calls.filter(c => c.startsWith('docker rm') || c.startsWith('docker run'))).toEqual([]);
  });

  /* The updaters released from v0.44.0 start the next one with three words, and a nodes updater they started gives three. */
  it('starts as the updaters released from v0.44.0 start it, given no folder: no mount of the computer and no volume', async () => {
    const r = await updater(['start-nodes', SERVER, NEXT, HOST], { STUB_NODES_UPDATERS: 'old-1', STUB_NODES_UPDATER_IMAGE: SELF });
    expect(r.code).toBe(0);
    expect(runs(r.calls)).toEqual([`${FIRST} ${NEXT} nodes ${SERVER} ${NEXT} ${HOST}`]);
    const moved = await look({}, { updater: NEXT });
    expect(moves(moved.calls)).toEqual([`docker run -d --rm --name ${name}-move -v /var/run/docker.sock:/var/run/docker.sock ${NEXT} start-nodes ${SERVER} ${NEXT} ${HOST}`]);
  });

  it('rejects symlinked HORNHOOF_HOST_DIR or symlinked parent folder without measuring the link target or clobbering host-disk.json', async () => {
    const m = machine();
    const prior = JSON.stringify({ at: '2026-12-07T08:00:00Z', total: 500_000_000_000, free: 100_000_000_000 });
    writeFileSync(join(m.shared, 'host-disk.json'), prior);

    /* Symlink directly at /host-disk pointing to / (container rootfs). */
    rmSync(m.folder, { recursive: true, force: true });
    symlinkSync('/', m.folder);
    expect((await look({ ...current, ...m.env })).code).toBe(0);
    expect(readFileSync(join(m.shared, 'host-disk.json'), 'utf8')).toBe(prior);

    /* Dangling symlink at /host-disk must not overwrite host-disk.json with {at, why}. */
    rmSync(m.folder, { force: true });
    symlinkSync(join(m.shared, 'missing-target'), m.folder);
    expect((await look({ ...current, ...m.env })).code).toBe(0);
    expect(readFileSync(join(m.shared, 'host-disk.json'), 'utf8')).toBe(prior);

    /* Symlinked parent directory containing a real host-disk subfolder. */
    const realTarget = mkdtempSync(join(tmpdir(), 'hh-real-parent-'));
    onTestFinished(() => rmSync(realTarget, { recursive: true, force: true }));
    mkdirSync(join(realTarget, 'host-disk'));
    const linkParent = join(dirname(m.folder), 'linked-home');
    symlinkSync(realTarget, linkParent);
    expect((await look({ ...current, ...m.env, HORNHOOF_HOST_DIR: join(linkParent, 'host-disk') })).code).toBe(0);
    expect(readFileSync(join(m.shared, 'host-disk.json'), 'utf8')).toBe(prior);
  });

  it('self-upgrades cleanly without forwarding an invalid or symlinked HORNHOOF_HOST_DIR that would wedge start-nodes', async () => {
    const m = machine();
    rmSync(m.folder, { recursive: true, force: true });
    symlinkSync('/', m.folder);
    for (const bad of [`${m.folder}/../host-disk`, `${m.folder}/`, m.folder]) {
      const r = await look({ ...m.env, HORNHOOF_HOST_DIR: bad }, { updater: NEXT });
      expect(r.code).toBe(0);
      expect(moves(r.calls)).toEqual([`docker run -d --rm --name ${name}-move -v /var/run/docker.sock:/var/run/docker.sock ${NEXT} start-nodes ${SERVER} ${NEXT} ${HOST}`]);
    }
  });

  it('keeps the existing updater intact in start-nodes when the mount or volume pre-flight fails', async () => {
    const stubDir = mkdtempSync(join(tmpdir(), 'hh-docker-wrap-'));
    onTestFinished(() => rmSync(stubDir, { recursive: true, force: true }));
    const realStubs = fileURLToPath(new URL('./updater-stubs', import.meta.url));
    const toolsDir = mkdtempSync(join(tmpdir(), 'hh-jq-wrap-'));
    onTestFinished(() => rmSync(toolsDir, { recursive: true, force: true }));
    if (JQ) symlinkSync(JQ, join(toolsDir, 'jq'));
    const wrap = join(stubDir, 'docker');
    writeFileSync(
      wrap,
      [
        '#!/usr/bin/env bash',
        'if [ "${1:-}" = run ] && [[ " $* " == *" --mount type=bind,source="* ]]; then',
        '  printf "docker %s\\n" "$*" >> "$STUB_LOG"',
        '  echo "bind source path does not exist" >&2',
        '  exit 125',
        'fi',
        `exec "${join(realStubs, 'docker')}" "$@"`,
      ].join('\n'),
      { mode: 0o755 },
    );
    const r = await updater(
      ['start-nodes', SERVER, NEXT, HOST, FOLDER],
      { PATH: `${stubDir}:${realStubs}:${toolsDir}:/usr/bin:/bin`, STUB_NODES_UPDATERS: 'old-1', STUB_NODES_UPDATER_IMAGE: SELF },
    );
    expect(r.code).not.toBe(0);
    expect(r.calls.filter(c => c.startsWith('docker rm'))).toEqual([]);
  });

  it('refreshes host-disk.json during a blocked node drain so the 15-minute measurement does not expire', async () => {
    const m = machine();
    const holdDir = mkdtempSync(join(tmpdir(), 'hh-drain-hold-'));
    onTestFinished(() => rmSync(holdDir, { recursive: true, force: true }));
    const holdInfo = join(holdDir, 'held');
    const diskJson = join(m.shared, 'host-disk.json');

    const child = spawn(
      'bash',
      [fileURLToPath(new URL('../../updater/updater.sh', import.meta.url)), 'nodes', SERVER, SELF, HOST, '--once'],
      {
        detached: true,
        stdio: ['ignore', 'pipe', 'pipe'],
        env: {
          ...process.env,
          PATH: `${fileURLToPath(new URL('./updater-stubs', import.meta.url))}:${dirname(JQ)}:/usr/bin:/bin`,
          TMPDIR: holdDir,
          HOME: holdDir,
          STUB_LOG: join(holdDir, 'stub.log'),
          STUB_STATE: holdDir,
          STUB_SERVED: serve(holdDir, {}),
          HORNHOOF_INSTALLER: bundled(holdDir),
          STUB_PLAN_NODES: `${CLAUDE}=${PLAN_A}=${OLD_NODE}`,
          STUB_INSTALLER_HOLD: holdInfo,
          ...m.env,
          HORNHOOF_MEASURE_BEAT_S: '0.05',
        },
      },
    );
    onTestFinished(() => killProcessGroup(child.pid));

    await eventually(() => existsSync(holdInfo) && existsSync(diskJson));
    /* Overwrite host-disk.json with a marker while wait "$pid" is blocked, then verify the background beat refreshes it. */
    writeFileSync(diskJson, JSON.stringify({ at: '2020-01-01T00:00:00Z', total: 1, free: 1 }));
    await eventually(() => {
      const refreshed = JSON.parse(readFileSync(diskJson, 'utf8')) as { at: string; total: number };
      return refreshed.at !== '2020-01-01T00:00:00Z' && refreshed.total > 1;
    });
    /* Release the held installer FIFO and verify clean exit 0. */
    writeFileSync(join(holdDir, 'installer-hold'), 'go\n');
    const [exitCode] = (await once(child, 'exit')) as [number | null];
    expect(exitCode).toBe(0);
  });
});

describe('updater nodes process group cleanup', () => {
  const leakedPids = new Set<number>();
  const tempDirs: string[] = [];

  afterEach(() => {
    for (const pid of leakedPids) killProcessGroup(pid);
    leakedPids.clear();
    for (const dir of tempDirs.splice(0)) rmSync(dir, { recursive: true, force: true });
  });

  it('stops background node installers and updater.sh when a test fails in afterEach', async () => {
    const repoRoot = fileURLToPath(new URL('../../..', import.meta.url));
    const work = mkdtempSync(join(tmpdir(), 'hh-nodes-abort-'));
    tempDirs.push(work);
    const holdFile = join(work, 'hold');
    const resultFile = join(work, 'result.json');
    const probeConfig = join(work, 'vitest.probe.config.mjs');
    writeFileSync(
      probeConfig,
      `export default { root: ${JSON.stringify(repoRoot)}, test: { pool: 'forks', testTimeout: 0, hookTimeout: 0, reporters: ['default'], include: ['apps/server/test/updater-nodes.test.ts'] } };\n`,
    );
    const runner = spawn(
      process.execPath,
      [join(repoRoot, 'node_modules/vitest/vitest.mjs'), 'run', '--config', probeConfig, 'apps/server/test/updater-nodes.test.ts', '-t', 'updater nodes abort probe'],
      {
        cwd: repoRoot,
        env: {
          ...process.env,
          VITEST: '',
          VITEST_WORKER_ID: '',
          VITEST_POOL_ID: '',
          HH_TEST_REPORT: '',
          HH_TEST_PART: '',
          HH_TEST_FILES: '',
          HH_NODES_ABORT_HOLD: holdFile,
          HH_NODES_ABORT_RESULT: resultFile,
        },
        stdio: 'ignore',
      },
    );
    await once(runner, 'exit');
    const observed = JSON.parse(readFileSync(resultFile, 'utf8')) as {
      installerPid: number; updaterPid: number; installerAlive: boolean; updaterAlive: boolean;
    };
    leakedPids.add(observed.installerPid);
    leakedPids.add(observed.updaterPid);
    expect(observed.installerAlive).toBe(false);
    expect(observed.updaterAlive).toBe(false);
    expect(pidAlive(observed.installerPid)).toBe(false);
    expect(pidAlive(observed.updaterPid)).toBe(false);
  });
});

const nodesAbortHold = process.env.HH_NODES_ABORT_HOLD;
const nodesAbortResult = process.env.HH_NODES_ABORT_RESULT;
if (nodesAbortHold && nodesAbortResult) {
  describe('updater nodes abort probe', () => {
    let saved = { installerPid: 0, updaterPid: 0 };
    it('fails while a background node installer is running', async () => {
      void look({ STUB_PLAN_NODES: `${CLAUDE}=${PLAN_A}=${OLD_NODE}`, STUB_INSTALLER_HOLD: nodesAbortHold }).catch(() => {});
      await eventually(() => existsSync(nodesAbortHold) && readFileSync(nodesAbortHold, 'utf8').includes('\n'));
      const [installerPid, updaterPid] = readFileSync(nodesAbortHold, 'utf8').trim().split(/\s+/).map(Number);
      saved = { installerPid: installerPid!, updaterPid: updaterPid! };
      writeFileSync(nodesAbortResult, JSON.stringify({ ...saved, installerAlive: true, updaterAlive: true }));
      throw new Error('simulated failure');
    });
    it('observes cleanup right after afterEach', () => {
      writeFileSync(nodesAbortResult, JSON.stringify({ ...saved, installerAlive: pidAlive(saved.installerPid), updaterAlive: pidAlive(saved.updaterPid) }));
      expect(saved.updaterPid).toBeGreaterThan(1);
    });
  });
}
