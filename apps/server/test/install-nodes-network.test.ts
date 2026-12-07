/* A computer's nodes reach their company's front over a Docker network of their own, whatever address either container
   has: only the front and those nodes are on it. */
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { SCRIPT, SERVER, SUB_A, SUB_B, install } from './install-script-helpers.js';
import { cidrsOverlap, LAN_ADDR_A, LAN_ROUTE_A, makeComputer } from './multi-company-computers.js';

const COMPOSE = fileURLToPath(new URL('../../../compose.yaml', import.meta.url));
const WORKER_COMPOSE = fileURLToPath(new URL('../../../compose.worker.yaml', import.meta.url));
const UPDATER_LIB = fileURLToPath(new URL('../../updater/lib/', import.meta.url));

const COMPANY_A = '0a0a0a0a-0000-4000-8000-00000000000a';
const COMPANY_B = '0b0b0b0b-0000-4000-8000-00000000000b';
const SERVER_B = 'https://b.example.test';
const core = (company: string, ticket = 'T') => `core hornhoof-qwerty ${ticket.repeat(43)} 8080 ${company}`;
const plan = (id: string, provider: string) => `${id} ${provider} node-key-aaaaaaaaaaaaaaaa`;
const body = (...lines: string[]) => lines.map(line => `${line}\\n`).join('');
const NODE_A = `hornhoof-claude-${SUB_A.slice(0, 8)}`;
const NODE_B = `hornhoof-codex-${SUB_B.slice(0, 8)}`;
const SUB_C = '3a4b5c6d-0000-4000-8000-000000000003';
const NODE_AG = `hornhoof-antigravity-${SUB_C.slice(0, 8)}`;
const OLD_IMAGE = 'ghcr.io/invariant0x/hornhoof-node:before';
const NEW_IMAGE = 'ghcr.io/invariant0x/hornhoof-node:after';

/* The words that put a node on the network its computer's front shares with it. */
const onNetwork = (project: string) => ` --network ${project}_nodes --label hornhoof.network=${project}_nodes -e HORNHOOF_FRONT_URL=http://front:8080 `;
const starts = (calls: string[]) => calls.filter(call => call.startsWith('docker run -d '));
const startOf = (calls: string[], name: string) => starts(calls).find(call => call.includes(` --name ${name} `))!;
const waitOf = (calls: string[], name: string) => calls.find(call => call.startsWith('docker run --rm') && call.endsWith(' wait-update') && call.includes(` -v ${name}:/data:ro `))!;

const SUBNETS = ['HORNHOOF_SUBNET', 'HORNHOOF_INTERNAL_SUBNET', 'HORNHOOF_NODES_SUBNET'] as const;
function disjoint(subnets: string[]): void {
  for (const [at, one] of subnets.entries()) {
    expect(one).toMatch(/^\d+\.\d+\.\d+\.\d+\/24$/);
    for (const other of subnets.slice(at + 1)) expect(cidrsOverlap(one, other), `${one} ${other}`).toBe(false);
  }
}

/* The folder of a core a build from before this network set up, with the networks that build made. */
function olderCore(computer: ReturnType<typeof makeComputer>) {
  const folder = computer.folder('hornhoof-qwerty');
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, '.env'), [
    'COMPOSE_PROJECT_NAME=hornhoof-qwerty', 'COMPOSE_FILE=compose.yaml:compose.worker.yaml', `HORNHOOF_SERVER_DIR=${folder}`,
    'HORNHOOF_ROLE=worker', `HORNHOOF_COMPANY=${COMPANY_A}`, `HORNHOOF_JOIN_SERVER=${SERVER}`, `HORNHOOF_SERVERS=${SERVER}`,
    `HORNHOOF_MACHINE_ID=${'ab'.repeat(16)}`, 'HORNHOOF_PORT=8080', 'HORNHOOF_PEER_PORT=8180',
    'HORNHOOF_SUBNET=10.200.0.0/24', 'HORNHOOF_INTERNAL_SUBNET=10.200.1.0/24', '',
  ].join('\n'));
  return folder;
}
const OLDER_NETWORKS = 'n-def|hornhoof-qwerty_default|hornhoof-qwerty|10.200.0.0/24,|false||subnets n-int|hornhoof-qwerty_internal|hornhoof-qwerty|10.200.1.0/24,|true||subnets';

/* The core's own updater moving the computer to a new build. */
function coreUpdate(computer: ReturnType<typeof makeComputer>, folder: string, env: Record<string, string> = {}) {
  return install({
    args: ['worker'],
    env: {
      HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
      STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_HOSTNAME: 'updater-cid',
      HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_SERVER_DIR: folder, HORNHOOF_PULLED: '1',
      STUB_DOCKER_NETWORKS: OLDER_NETWORKS,
      STUB_CONTAINERS: `${NODE_A}=${SERVER} ${NODE_B}=${SERVER}`,
      STUB_NODE_IMAGES: `${NODE_A}=${OLD_IMAGE} ${NODE_B}=${OLD_IMAGE}`,
      STUB_NODE_SERVERS: `${NODE_A}=http://host.docker.internal:8080 ${NODE_B}=http://host.docker.internal:8080`,
      ...env,
    },
  });
}

/* After the updater has its turn, run its real installer dispatch against the same Docker stub as the original install. */
function updateOn(computer: ReturnType<typeof makeComputer>, folder: string, env: Record<string, string>, copy = false) {
  const work = join(computer.root, copy ? 'copy-update' : 'worker-update');
  const build = join(work, 'after');
  mkdirSync(build, { recursive: true });
  copyFileSync(SCRIPT, join(build, 'install.sh'));
  copyFileSync(COMPOSE, join(build, 'compose.yaml'));
  copyFileSync(WORKER_COMPOSE, join(build, 'compose.worker.yaml'));
  if (copy) writeFileSync(join(work, 'replica.json'), '{}');
  const script = join(work, 'update');
  writeFileSync(script, `#!/usr/bin/env bash
set -eu
. "$STUB_UPDATER_LIB/state.sh"
. "$STUB_UPDATER_LIB/server.sh"
. "$STUB_UPDATER_LIB/update.sh"
WORK=$STUB_UPDATE_WORK
CONTROL=$WORK
SERVER_DIR=$HORNHOOF_SERVER_DIR
ROLE=data
UPDATER_REV=2
installer_control() { mkdir -p "$1"; }
read_kind
status=0
run_installer after ghcr.io/invariant0x/hornhoof:after "$STUB_UPDATE_NODE" ghcr.io/invariant0x/hornhoof-updater:after || status=$?
cat "$WORK/install.log"
exit "$status"
`);
  return install({
    script, args: [], tty: '', env: {
      HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
      STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_HOSTNAME: 'updater-cid',
      STUB_UPDATER_LIB: UPDATER_LIB, STUB_UPDATE_WORK: work, STUB_UPDATE_NODE: NEW_IMAGE,
      HORNHOOF_SERVER_DIR: folder, HORNHOOF_SERVER: '',
      ...env,
    },
  });
}

describe('the network a computer\'s nodes share with their front', () => {
  it('has the front alone of every service on it, beside the nodes the installer puts there', () => {
    const compose = readFileSync(COMPOSE, 'utf8').split('\n').filter(line => !/^\s*#/.test(line)).join('\n');
    const services = compose.slice(compose.indexOf('services:'), compose.indexOf('\nnetworks:'));
    const blocks = services.split(/\n(?= {2}[a-z][a-z-]*:\n)/).slice(1);
    const on = blocks.filter(block => /\n {4}networks:\n(?: {6}- .*\n)* {6}- nodes\b/.test(`${block}\n`)).map(block => block.trim().split(':')[0]);
    expect(on).toEqual(['front']);
    expect(compose).toMatch(/\n {2}nodes:\n {4}ipam:\n {6}config:\n {8}- subnet: \$\{HORNHOOF_NODES_SUBNET:-10\.253\.0\.0\/24\}\n/);
    expect(compose).not.toMatch(/network_mode/);
    expect(readFileSync(WORKER_COMPOSE, 'utf8')).not.toMatch(/networks:/);
  });

  it("starts each node of a computer that joins on that network, where it goes to the front by name", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const run = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude'), plan(SUB_B, 'codex')) });
    expect(run.code, run.out).toBe(0);
    expect(starts(run.calls)).toHaveLength(2);
    for (const start of starts(run.calls)) expect(start).toContain(onNetwork('hornhoof-qwerty'));
    /* The node keeps the computer's own address, which an installer from before this network puts it back on. */
    expect(run.calls).toContain(`stdin http://host.docker.internal:8080 ${SUB_A} claude node-key-aaaaaaaaaaaaaaaa`);
    const env = computer.dotEnv('hornhoof-qwerty');
    disjoint(SUBNETS.map(key => env[key]!));
    expect(computer.networks()).toContainEqual(expect.objectContaining({ name: 'hornhoof-qwerty_nodes', subnet: env.HORNHOOF_NODES_SUBNET, internal: false }));
  });

  it("keeps the nodes of two companies on one computer apart, each on its own company's network", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const first = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(first.code, first.out).toBe(0);
    const second = computer.runJoin(['--server', SERVER_B], { STUB_JOIN_BODY: body(core(COMPANY_B, 'U'), plan(SUB_B, 'codex')) });
    expect(second.code, second.out).toBe(0);
    expect(startOf(first.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
    expect(startOf(second.calls, NODE_B)).toContain(onNetwork('hornhoof-qwerty-2'));
    expect(second.calls.some(call => call.includes('--network hornhoof-qwerty_nodes'))).toBe(false);
    const [a, b] = [computer.dotEnv('hornhoof-qwerty'), computer.dotEnv('hornhoof-qwerty-2')];
    disjoint([...SUBNETS.map(key => a[key]!), ...SUBNETS.map(key => b[key]!)]);

    /* Updating the first company moves its node alone, to its own network, whichever front Docker names first. */
    const fronts = join(computer.portsDir, 'fronts');
    writeFileSync(fronts, `${readFileSync(fronts, 'utf8').trim().split('\n').reverse().join('\n')}\n`);
    const update = install({
      args: [],
      env: {
        HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_CONTAINERS: `${NODE_A}=${SERVER} ${NODE_B}=${SERVER_B}`,
        STUB_NODE_SERVERS: `${NODE_A}=http://host.docker.internal:8080 ${NODE_B}=http://host.docker.internal:8081`,
      },
    });
    expect(update.code, update.out).toBe(0);
    expect(starts(update.calls)).toHaveLength(1);
    expect(startOf(update.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
    expect(update.calls.some(call => call.includes('hornhoof-qwerty-2_nodes'))).toBe(false);
  });

  it('moves the nodes that run already at the next update of the core, with nothing to do by hand', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    const run = coreUpdate(computer, folder);
    expect(run.code, run.out).toBe(0);
    const up = run.calls.findIndex(call => call === 'docker compose up -d --no-build keeper front');
    expect(up).toBeGreaterThan(-1);
    for (const name of [NODE_A, NODE_B]) {
      /* The new build asks, over the new network, whether the node is free: its old way to the front may be closed. */
      expect(waitOf(run.calls, name)).toContain(onNetwork('hornhoof-qwerty'));
      expect(startOf(run.calls, name)).toContain(onNetwork('hornhoof-qwerty'));
      expect(run.calls.indexOf(waitOf(run.calls, name))).toBeGreaterThan(up);
    }
    expect(run.calls.some(call => call.startsWith('docker compose down'))).toBe(false);
    const env = computer.dotEnv('hornhoof-qwerty');
    expect(env).toMatchObject({ HORNHOOF_SUBNET: '10.200.0.0/24', HORNHOOF_INTERNAL_SUBNET: '10.200.1.0/24' });
    disjoint(SUBNETS.map(key => env[key]!));
  });

  it("keeps the new subnet clear of the computer's own addresses when the updater chooses it", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    writeFileSync(join(folder, '.env'), `${readFileSync(join(folder, '.env'), 'utf8')}HORNHOOF_ADDRESSES=10.200.2.7,10.200.3.9\n`);
    const run = coreUpdate(computer, folder);
    expect(run.code, run.out).toBe(0);
    const subnet = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    for (const taken of ['10.200.2.0/24', '10.200.3.0/24']) expect(cidrsOverlap(subnet, taken)).toBe(false);
  });

  /* An update that wrote its subnet down and never made the network, while another company's updater took the same range
     and made its own: the next update takes a free one, or it would fail on that range every time. */
  it('takes a free subnet at an update when the one its settings name was never made and another network holds it', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    writeFileSync(join(folder, '.env'), `${readFileSync(join(folder, '.env'), 'utf8')}HORNHOOF_NODES_SUBNET=10.200.2.0/24\n`);
    const run = coreUpdate(computer, folder, { STUB_DOCKER_NETWORKS: `${OLDER_NETWORKS} n-home|hornhoof-home_nodes|hornhoof-home|10.200.2.0/24,|false||subnets` });
    expect(run.code, run.out).toBe(0);
    const subnet = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    expect(cidrsOverlap(subnet, '10.200.2.0/24')).toBe(false);
    disjoint(SUBNETS.map(key => computer.dotEnv('hornhoof-qwerty')[key]!));
    expect(computer.networks()).toContainEqual(expect.objectContaining({ name: 'hornhoof-qwerty_nodes', subnet }));
  });

  it("keeps the network an update makes clear of the computer's own routes, which only a container on the computer's network sees", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    /* A VPN of the computer's own: a network over its range would take the computer's traffic there to the nodes. */
    const vpn = '10.200.2.0/23';
    const run = coreUpdate(computer, folder, {
      HORNHOOF_HOST_OS: 'linux', HORNHOOF_UPDATER_REF: 'ghcr.io/invariant0x/hornhoof-updater:next', STUB_HOST_ROUTE: `${vpn} dev tun0 scope link`,
    });
    expect(run.code, run.out).toBe(0);
    expect(run.calls).toContain('docker run --rm --pull never --network host --entrypoint ip ghcr.io/invariant0x/hornhoof-updater:next -4 route show');
    const subnet = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    expect(cidrsOverlap(subnet, vpn)).toBe(false);
    disjoint(SUBNETS.map(key => computer.dotEnv('hornhoof-qwerty')[key]!));
  });

  it('keeps the subnet it has, and remakes no network, when the installer runs again', () => {
    const computer = makeComputer(LAN_ADDR_A, `${LAN_ROUTE_A}\n10.200.2.0/24 dev wg0 proto kernel scope link src 10.200.2.5`);
    const join_ = () => computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    const first = join_();
    expect(first.code, first.out).toBe(0);
    const chosen = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    expect(cidrsOverlap(chosen, '10.200.2.0/24')).toBe(false);
    const again = join_();
    expect(again.code, again.out).toBe(0);
    expect(computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET).toBe(chosen);
    expect(again.calls.some(call => call.startsWith('docker compose down'))).toBe(false);
  });

  it('makes the network again when one of the computer comes to overlap it, with its nodes taken off and put back', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const join_ = (env: Record<string, string> = {}) => computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')), ...env });
    const first = join_();
    expect(first.code, first.out).toBe(0);
    const chosen = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    /* A route that came up later, such as a VPN's, takes the same range. */
    const again = join_({ STUB_IP_ROUTE: `${LAN_ROUTE_A}\n${chosen} dev wg0 proto kernel scope link src ${chosen.replace(/0\/24$/, '5')}` });
    expect(again.code, again.out).toBe(0);
    const moved = computer.dotEnv('hornhoof-qwerty').HORNHOOF_NODES_SUBNET!;
    expect(cidrsOverlap(moved, chosen)).toBe(false);
    const off = again.calls.indexOf(`docker network disconnect hornhoof-qwerty_nodes ${NODE_A}`);
    const down = again.calls.indexOf('docker compose down --remove-orphans');
    expect(off).toBeGreaterThan(-1);
    expect(down).toBeGreaterThan(off);
    expect(again.calls.indexOf(`docker network connect hornhoof-qwerty_nodes ${NODE_A}`)).toBeGreaterThan(down);
    expect(computer.networks()).toContainEqual(expect.objectContaining({ name: 'hornhoof-qwerty_nodes', subnet: moved }));
    expect(readFileSync(join(computer.portsDir, 'attached'), 'utf8').split('\n')).toContain(`hornhoof-qwerty_nodes|${NODE_A}`);
  });

  it('takes another subnet when Docker says the one it chose overlaps', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const run = computer.runJoin([], { STUB_SUBNET_OVERLAP: '10.200.2.0/24', STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(run.code, run.out).toBe(0);
    const env = computer.dotEnv('hornhoof-qwerty');
    expect(env.HORNHOOF_NODES_SUBNET).not.toBe('10.200.2.0/24');
    disjoint(SUBNETS.map(key => env[key]!));
    expect(startOf(run.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
  });

  it("moves a node of the server's own computer that joined through localhost, and leaves one at the public address", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const first = computer.runServer();
    expect(first.code, first.out).toBe(0);
    const folder = computer.folder();
    writeFileSync(join(folder, '.env'), readFileSync(join(folder, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER}`));
    const update = computer.runServer([], {
      HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_SERVER_DIR: folder, STUB_HOSTNAME: 'updater-cid',
      STUB_CONTAINERS: `${NODE_A}=http://localhost:8080 ${NODE_B}=${SERVER}`,
    });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toContain(onNetwork('hornhoof'));
    expect(startOf(update.calls, NODE_B)).not.toContain('--network');
    expect(startOf(update.calls, NODE_B)).not.toContain('HORNHOOF_FRONT_URL');
  });

  it('leaves a node as before where the front of the computer shares no network with it', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    /* A core of a build from before: its compose file names no such network. */
    const run = computer.runJoin([], { STUB_REAL_COMPOSE: '', STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(run.code, run.out).toBe(0);
    expect(startOf(run.calls, NODE_A)).toContain('--add-host host.docker.internal:host-gateway');
    expect(startOf(run.calls, NODE_A)).not.toContain('--network');
    expect(startOf(run.calls, NODE_A)).not.toContain('HORNHOOF_FRONT_URL');
  });

  it('leaves a node that could not be pointed at the computer where it was, off the network', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    const run = coreUpdate(computer, folder, {
      STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`, STUB_SET_SERVER: 'fail',
    });
    expect(run.code, run.out).toBe(0);
    expect(run.out).toContain(`so it goes on through ${SERVER}`);
    expect(startOf(run.calls, NODE_A)).not.toContain('--network');
  });

  it("reuses the company's data front network across IP changes when a separate worker updates on a multi-company machine", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const otherHome = join(computer.root, 'data-owner');
    mkdirSync(otherHome, { recursive: true });

    /* Company A runs its front in a separate HORNHOOF_ROLE=data installation under another user's home, while Company B
       runs its own server and worker beside them on the same physical host. */
    const dataA = install({
      args: ['server', '--name', 'alpha'],
      tty: '\n',
      env: {
        HOME: otherHome, HORNHOOF_HOME: join(otherHome, '.hornhoof'), HORNHOOF_DIR: join(otherHome, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_IP_ADDR: LAN_ADDR_A, STUB_IP_ROUTE: LAN_ROUTE_A,
      },
    });
    expect(dataA.code, dataA.out).toBe(0);
    const dataADir = join(otherHome, 'hornhoof-alpha');
    expect(readFileSync(join(dataADir, '.env'), 'utf8')).toContain('PUBLIC_URL=http://localhost:8080');

    const dataB = computer.runServer(['--name', 'beta']);
    expect(dataB.code, dataB.out).toBe(0);
    const dataBDir = computer.folder('hornhoof-beta');
    writeFileSync(
      join(dataBDir, '.env'),
      `${readFileSync(join(dataBDir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER_B}`)}HORNHOOF_ROLE=data\nHORNHOOF_COMPANY=${COMPANY_B}\n`,
    );

    const workerB = computer.runJoin(['--server', SERVER_B], {
      STUB_JOIN_BODY: body(`core hornhoof-bwork ${'U'.repeat(43)} 8081 ${COMPANY_B}`, plan(SUB_B, 'codex')),
    });
    expect(workerB.code, workerB.out).toBe(0);

    /* Company A's separate HORNHOOF_ROLE=worker installation on the same host has no front of its own running (or runs on
       another port), and NODE_AG previously sat on docker0 at 172.17.0.2 with a pinned DOCKER-USER rule to 8080. */
    const workerADir = computer.folder('hornhoof-awork');
    mkdirSync(workerADir, { recursive: true });
    writeFileSync(join(workerADir, '.env'), [
      'COMPOSE_PROJECT_NAME=hornhoof-awork', 'COMPOSE_FILE=compose.yaml:compose.worker.yaml', `HORNHOOF_SERVER_DIR=${workerADir}`,
      'HORNHOOF_ROLE=worker', `HORNHOOF_COMPANY=${COMPANY_A}`, `HORNHOOF_JOIN_SERVER=${SERVER}`, `HORNHOOF_SERVERS=${SERVER}`,
      `HORNHOOF_MACHINE_ID=${'cd'.repeat(16)}`, 'HORNHOOF_PORT=8084', 'HORNHOOF_PEER_PORT=8184',
      'HORNHOOF_SUBNET=10.200.20.0/24', 'HORNHOOF_INTERNAL_SUBNET=10.200.21.0/24', 'HORNHOOF_NODES_SUBNET=10.200.22.0/24',
      `HORNHOOF_NODE_REF=${NEW_IMAGE}`, '',
    ].join('\n'));
    for (const file of [COMPOSE, WORKER_COMPOSE]) writeFileSync(join(workerADir, file.endsWith('worker.yaml') ? 'compose.worker.yaml' : 'compose.yaml'), readFileSync(file, 'utf8'));

    const dockerDaemonEnv = {
      STUB_SERVERS: `hornhoof-alpha:${dataADir}:8080 hornhoof-beta:${dataBDir}:8081`,
      STUB_CORES: `hornhoof-bwork:${computer.folder('hornhoof-bwork')}:8082 hornhoof-awork:${workerADir}:8084`,
      STUB_DATA_COMPANIES: `hornhoof-alpha=${COMPANY_A} hornhoof-beta=${COMPANY_B}`,
      STUB_CONTAINERS: `${NODE_AG}=${SERVER} ${NODE_B}=${SERVER_B}`,
      STUB_NODE_IMAGES: `${NODE_AG}=${OLD_IMAGE} ${NODE_B}=${NEW_IMAGE}`,
      STUB_NODE_SERVERS: `${NODE_AG}=http://host.docker.internal:8080 ${NODE_B}=http://host.docker.internal:8081`,
      STUB_EXTRA_HOSTS: `${NODE_AG}=host.docker.internal:host-gateway ${NODE_B}=host.docker.internal:host-gateway`,
      STUB_INITIAL_ENDPOINTS: `${NODE_AG}|bridge|172.17.0.2|`,
      STUB_DOCKER_USER_ALLOW: '172.17.0.2:8080',
    };

    const update = updateOn(computer, workerADir, dockerDaemonEnv);
    expect(update.code, update.out).toBe(0);
    expect(waitOf(update.calls, NODE_AG)).toContain(onNetwork('hornhoof-alpha'));
    expect(startOf(update.calls, NODE_AG)).toContain(onNetwork('hornhoof-alpha'));
    expect(update.calls.some(call => call.includes('hornhoof-beta_nodes') || call.includes('hornhoof-bwork_nodes'))).toBe(false);
    expect(starts(update.calls).some(call => call.includes(` --name ${NODE_B} `))).toBe(false);

    const endpoints = readFileSync(join(computer.portsDir, 'endpoints'), 'utf8').trim().split('\n');
    const agEndpoint = endpoints.find(line => line.startsWith(`${NODE_AG}|`))!.split('|');
    expect(agEndpoint[1]).toBe('hornhoof-alpha_nodes');
    expect(agEndpoint[2]).not.toBe('172.17.0.2');
    expect(agEndpoint[3]).toBe('http://front:8080');

    const dataUpdate = updateOn(computer, dataADir, {
      ...dockerDaemonEnv, STUB_INITIAL_ENDPOINTS: '', STUB_NODE_RUNNING: NEW_IMAGE,
      STUB_NODE_IMAGES: `${NODE_AG}=${NEW_IMAGE} ${NODE_B}=${NEW_IMAGE}`,
    }, true);
    expect(dataUpdate.code, dataUpdate.out).toBe(0);
    expect(starts(dataUpdate.calls)).toEqual([]);
    expect(readFileSync(join(computer.portsDir, 'endpoints'), 'utf8')).toContain(agEndpoint.join('|'));

    /* Even if a node was already replaced onto NEW_IMAGE while stranded on docker0, the worker's node check moves it
       onto the company's data front network once and leaves it alone on the next pass. */
    writeFileSync(join(computer.portsDir, 'attached'), `hornhoof-beta_nodes|${NODE_B}\n`);
    writeFileSync(join(computer.portsDir, 'endpoints'), `${NODE_AG}|bridge|172.17.0.2|\n`);
    const healEnv = {
      HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
      STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_HOSTNAME: 'updater-awork',
      HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_WORKER_NODES: '1',
      HORNHOOF_SERVER_DIR: workerADir, HORNHOOF_PULLED: '1', HORNHOOF_NODE_REF: NEW_IMAGE, HORNHOOF_SERVER: '',
      ...dockerDaemonEnv,
      STUB_NODE_IMAGES: `${NODE_AG}=${NEW_IMAGE} ${NODE_B}=${NEW_IMAGE}`,
      STUB_INITIAL_ENDPOINTS: '',
    };
    const healed = install({ args: ['worker'], tty: '', env: healEnv });
    expect(healed.code, healed.out).toBe(0);
    expect(startOf(healed.calls, NODE_AG)).toContain(onNetwork('hornhoof-alpha'));
    const steady = install({ args: ['worker'], tty: '', env: healEnv });
    expect(steady.code, steady.out).toBe(0);
    expect(starts(steady.calls)).toEqual([]);
  });

  it("keeps plan nodes on the server's front network when the data server updates before the separate worker", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    expect(computer.runServer(['--name', 'alpha']).code).toBe(0);
    expect(computer.runServer(['--name', 'beta']).code).toBe(0);
    const alphaDir = computer.folder('hornhoof-alpha');
    const betaDir = computer.folder('hornhoof-beta');
    const workerDir = computer.folder('hornhoof-awork');
    const previousServer = 'https://old-alpha.example.test';
    writeFileSync(join(alphaDir, '.env'), readFileSync(join(alphaDir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER}`));
    writeFileSync(join(betaDir, '.env'), readFileSync(join(betaDir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER_B}`));

    const workerA = computer.runJoin([], {
      STUB_JOIN_BODY: body(`core hornhoof-awork ${'T'.repeat(43)} 8080 ${COMPANY_A}`, plan(SUB_C, 'antigravity')),
      STUB_SERVERS: `hornhoof-alpha:${alphaDir}:8080 hornhoof-beta:${betaDir}:8081`,
      STUB_DATA_COMPANIES: `hornhoof-alpha=${COMPANY_A} hornhoof-beta=${COMPANY_B}`,
    });
    expect(workerA.code, workerA.out).toBe(0);
    /* Joining on a machine that already runs the company's data server puts the plan node on the data front network. */
    expect(startOf(workerA.calls, NODE_AG)).toContain(onNetwork('hornhoof-alpha'));
    const workerSettings = join(workerDir, '.env');
    writeFileSync(workerSettings, readFileSync(workerSettings, 'utf8').replace(/^HORNHOOF_SERVERS=.*$/m, `HORNHOOF_SERVERS=${SERVER},${previousServer}`));

    /* Simulate NODE_AG before #2355 sitting on bridge at 172.17.0.2 with a pinned DOCKER-USER rule when hornhoof-alpha updates first. */
    writeFileSync(join(computer.portsDir, 'attached'), '');
    writeFileSync(join(computer.portsDir, 'node-nets'), '');
    writeFileSync(join(computer.portsDir, 'endpoints'), `${NODE_AG}|bridge|172.17.0.2|\n`);

    const serverUpdate = updateOn(computer, alphaDir, {
      STUB_NODE_RUNNING: NEW_IMAGE,
      STUB_SERVERS: `hornhoof-alpha:${alphaDir}:8080 hornhoof-beta:${betaDir}:8081`,
      STUB_CORES: `hornhoof-awork:${workerDir}:8082`,
      STUB_DATA_COMPANIES: `hornhoof-alpha=${COMPANY_A} hornhoof-beta=${COMPANY_B}`,
      STUB_CONTAINERS: `${NODE_AG}= ${NODE_A}=${previousServer} ${NODE_B}=${SERVER_B}`,
      STUB_NODE_SERVERS: `${NODE_AG}=http://host.docker.internal:8082 ${NODE_A}=http://host.docker.internal:8082 ${NODE_B}=http://host.docker.internal:8081`,
      STUB_EXTRA_HOSTS: `${NODE_AG}=host.docker.internal:host-gateway`,
      STUB_DOCKER_USER_ALLOW: '172.17.0.2:8080',
    }, true);
    expect(serverUpdate.code, serverUpdate.out).toBe(0);
    expect(startOf(serverUpdate.calls, NODE_AG)).toBeDefined();
    expect(startOf(serverUpdate.calls, NODE_AG)).toContain(onNetwork('hornhoof-alpha'));
    expect(startOf(serverUpdate.calls, NODE_A)).toContain(onNetwork('hornhoof-alpha'));
    expect(serverUpdate.calls.some(call => call.includes('hornhoof-beta_nodes'))).toBe(false);
    expect(starts(serverUpdate.calls).some(call => call.includes(` --name ${NODE_B} `))).toBe(false);
    expect(serverUpdate.calls).not.toContain('docker compose up -d --no-build app node');

    const endpoint = readFileSync(join(computer.portsDir, 'endpoints'), 'utf8').split('\n').find(line => line.startsWith(`${NODE_AG}|`));
    expect(endpoint).toMatch(new RegExp(`^${NODE_AG}\\|hornhoof-alpha_nodes\\|[^|]+\\|http://front:8080$`));
    const workerUpdate = updateOn(computer, workerDir, {
      STUB_SERVERS: `hornhoof-alpha:${alphaDir}:8080 hornhoof-beta:${betaDir}:8081`,
      STUB_DATA_COMPANIES: `hornhoof-alpha=${COMPANY_A} hornhoof-beta=${COMPANY_B}`,
      STUB_CONTAINERS: `${NODE_AG}=${SERVER} ${NODE_A}=${previousServer} ${NODE_B}=${SERVER_B}`,
      STUB_NODE_IMAGES: `${NODE_AG}=${NEW_IMAGE} ${NODE_A}=${NEW_IMAGE} ${NODE_B}=${NEW_IMAGE}`,
      STUB_NODE_SERVERS: '',
    });
    expect(workerUpdate.code, workerUpdate.out).toBe(0);
    expect(starts(workerUpdate.calls)).toEqual([]);
  });

  it('finds a promoted data core in node mode without removing it on uninstall, and refuses a foreign front port', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const joined = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(joined.code, joined.out).toBe(0);
    const dataCore = computer.folder('hornhoof-qwerty');
    writeFileSync(join(dataCore, '.env'), `${readFileSync(join(dataCore, '.env'), 'utf8').replace('HORNHOOF_ROLE=worker', 'HORNHOOF_ROLE=data')}COMPOSE_PROFILES=data,builtin\n`);

    const second = computer.runServer(['--name', 'beta']);
    expect(second.code, second.out).toBe(0);
    const betaDir = computer.folder('hornhoof-beta');
    writeFileSync(join(betaDir, '.env'), readFileSync(join(betaDir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER_B}`));

    const sharedEnv = {
      HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
      STUB_PORTS_DIR: computer.portsDir,
      STUB_CORES: `hornhoof-qwerty:${dataCore}:8080`,
      STUB_SERVERS: `hornhoof-beta:${betaDir}:8081`,
      STUB_CONTAINERS: `${NODE_A}=${SERVER} ${NODE_B}=${SERVER_B}`,
      STUB_NODE_SERVERS: `${NODE_A}=http://host.docker.internal:8080 ${NODE_B}=http://host.docker.internal:8081`,
    };
    const updated = install({ args: [], env: { ...sharedEnv, STUB_INITIAL_ENDPOINTS: `${NODE_A}|bridge|172.17.0.2|`, STUB_DOCKER_USER_ALLOW: '172.17.0.2:8080' } });
    expect(updated.code, updated.out).toBe(0);
    expect(startOf(updated.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
    expect(updated.out).toContain(`Claude: ready (${NODE_A})`);

    /* --uninstall removes the plan node alone and never wipes a promoted HORNHOOF_ROLE=data folder. */
    const uninstalled = install({ args: ['--uninstall'], tty: 'y\nn\n', env: sharedEnv });
    expect(uninstalled.code, uninstalled.out).toBe(0);
    expect(uninstalled.calls).toContain(`docker rm -f ${NODE_A}`);
    expect(uninstalled.calls.some(call => call.includes('compose down'))).toBe(false);
    expect(readFileSync(join(dataCore, '.env'), 'utf8')).toContain('HORNHOOF_ROLE=data');
    expect(uninstalled.calls).not.toContain(`docker rm -f ${NODE_B}`);

    /* If port 8080 now belongs to Company B (hornhoof-beta), Company A's node never attaches to hornhoof-beta_nodes. */
    writeFileSync(join(computer.portsDir, 'fronts'), 'hornhoof-beta|8080|hornhoof-beta_default hornhoof-beta_nodes\n');
    writeFileSync(join(betaDir, '.env'), readFileSync(join(betaDir, '.env'), 'utf8').replace('HORNHOOF_PORT=8081', 'HORNHOOF_PORT=8080'));
    rmSync(dataCore, { recursive: true, force: true });
    const isolated = (servers: string) => install({
      args: ['--join', 'Ab3_d-Ef'.repeat(5) + 'xyz'],
      env: {
        HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, HORNHOOF_SERVER: SERVER,
        STUB_JOIN_BODY: body('core-here 8080', plan(SUB_A, 'claude')),
        STUB_SERVERS: servers,
      },
    });
    const identified = isolated(`hornhoof-beta:${betaDir}:8080`);
    rmSync(join(betaDir, '.env'));
    for (const result of [identified, isolated('')]) {
      expect(result.code, result.out).toBe(0);
      expect(result.calls).toContain(`stdin ${SERVER} ${SUB_A} claude node-key-aaaaaaaaaaaaaaaa`);
      expect(startOf(result.calls, NODE_A)).not.toContain('hornhoof-beta_nodes');
    }
  });

  /* A neighbour's data server under another user's home, which this run sees only through Docker. Its settings are the
     neighbour's own word: they may name any company's address. */
  function neighbourServer(computer: ReturnType<typeof makeComputer>, name: string, publicUrl: string) {
    const home = join(computer.root, `home-${name}`);
    mkdirSync(home, { recursive: true });
    const made = install({
      args: ['server', '--name', name],
      tty: '\n',
      env: {
        HOME: home, HORNHOOF_HOME: join(home, '.hornhoof'), HORNHOOF_DIR: join(home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_IP_ADDR: LAN_ADDR_A, STUB_IP_ROUTE: LAN_ROUTE_A,
      },
    });
    expect(made.code, made.out).toBe(0);
    const dir = join(home, `hornhoof-${name}`);
    writeFileSync(join(dir, '.env'), readFileSync(join(dir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${publicUrl}`));
    const port = readFileSync(join(computer.portsDir, 'fronts'), 'utf8').split('\n').find(line => line.startsWith(`hornhoof-${name}|`))!.split('|')[1];
    return { dir, port, words: `hornhoof-${name}:${dir}:${port}` };
  }

  it.each([
    ['a node update, which knows no company id', 'node', `hornhoof-beta=${COMPANY_B}`],
    ['a node update, where the neighbour\'s id cannot be read', 'node', ''],
    ['an update of the worker core, where the neighbour\'s id cannot be read', 'worker', ''],
  ])("never puts the company's node on a neighbour's front that names the company's address, at %s", (_, mode, companies) => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const joined = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(joined.code, joined.out).toBe(0);
    const coreDir = computer.folder('hornhoof-qwerty');
    const corePort = readFileSync(join(computer.portsDir, 'fronts'), 'utf8').split('\n').find(line => line.startsWith('hornhoof-qwerty|'))!.split('|')[1];
    const beta = neighbourServer(computer, 'beta', SERVER);

    const env = {
      HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
      STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1',
      STUB_CORES: `hornhoof-qwerty:${coreDir}:${corePort}`, STUB_SERVERS: beta.words, STUB_DATA_COMPANIES: companies,
      STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_IMAGES: `${NODE_A}=${OLD_IMAGE}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`,
      STUB_INITIAL_ENDPOINTS: `${NODE_A}|bridge|172.17.0.2|`,
    };
    const update = mode === 'node'
      ? install({ args: [], env })
      : install({
        args: ['worker'], tty: '', env: {
          ...env, STUB_HOSTNAME: 'updater-qwerty', HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_WORKER_NODES: '1',
          HORNHOOF_SERVER_DIR: coreDir, HORNHOOF_PULLED: '1', HORNHOOF_NODE_REF: NEW_IMAGE, HORNHOOF_SERVER: '',
        },
      });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toBeDefined();
    expect(update.calls.some(call => call.includes('hornhoof-beta_nodes'))).toBe(false);
    expect(update.calls).not.toContain(`stdin http://host.docker.internal:${beta.port}`);
    expect(startOf(update.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
  });

  it("chooses no front when two data servers on the computer both say they are the company's", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const joined = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(joined.code, joined.out).toBe(0);
    const coreDir = computer.folder('hornhoof-qwerty');
    const corePort = readFileSync(join(computer.portsDir, 'fronts'), 'utf8').split('\n').find(line => line.startsWith('hornhoof-qwerty|'))!.split('|')[1];
    const beta = neighbourServer(computer, 'beta', SERVER_B);
    const alpha = neighbourServer(computer, 'alpha', SERVER);

    const update = install({
      args: ['worker'], tty: '', env: {
        HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_HOSTNAME: 'updater-qwerty',
        HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_WORKER_NODES: '1',
        HORNHOOF_SERVER_DIR: coreDir, HORNHOOF_PULLED: '1', HORNHOOF_NODE_REF: NEW_IMAGE, HORNHOOF_SERVER: '',
        STUB_CORES: `hornhoof-qwerty:${coreDir}:${corePort}`, STUB_SERVERS: `${beta.words} ${alpha.words}`,
        STUB_DATA_COMPANIES: `hornhoof-beta=${COMPANY_A} hornhoof-alpha=${COMPANY_A}`,
        STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_IMAGES: `${NODE_A}=${OLD_IMAGE}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`,
      },
    });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toBeDefined();
    expect(update.calls.some(call => call.includes('hornhoof-beta_nodes') || call.includes('hornhoof-alpha_nodes'))).toBe(false);
    expect(update.calls.some(call => call.includes(`host.docker.internal:${beta.port}`) || call.includes(`host.docker.internal:${alpha.port}`))).toBe(false);
  });

  it("chooses no front at a node update when the user's own installs that name the server know two different companies", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const joined = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(joined.code, joined.out).toBe(0);
    const coreDir = computer.folder('hornhoof-qwerty');
    const fronts = () => readFileSync(join(computer.portsDir, 'fronts'), 'utf8').split('\n');
    const corePort = fronts().find(line => line.startsWith('hornhoof-qwerty|'))!.split('|')[1];
    const own = { HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof') };
    /* A data server in this user's own folders that also names the company's address, but knows another company. */
    const made = install({
      args: ['server', '--name', 'beta'], tty: '\n',
      env: { ...own, STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_IP_ADDR: LAN_ADDR_A, STUB_IP_ROUTE: LAN_ROUTE_A },
    });
    expect(made.code, made.out).toBe(0);
    const betaDir = join(computer.home, 'hornhoof-beta');
    writeFileSync(join(betaDir, '.env'), readFileSync(join(betaDir, '.env'), 'utf8').replace(/^PUBLIC_URL=.*$/m, `PUBLIC_URL=${SERVER}`));
    const betaPort = fronts().find(line => line.startsWith('hornhoof-beta|'))!.split('|')[1];

    const update = install({
      args: [], env: {
        ...own, STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1',
        STUB_CORES: `hornhoof-qwerty:${coreDir}:${corePort}`, STUB_SERVERS: `hornhoof-beta:${betaDir}:${betaPort}`,
        STUB_DATA_COMPANIES: `hornhoof-beta=${COMPANY_B}`,
        STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_IMAGES: `${NODE_A}=${OLD_IMAGE}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`,
        STUB_INITIAL_ENDPOINTS: `${NODE_A}|bridge|172.17.0.2|`,
      },
    });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toBeDefined();
    expect(update.calls.some(call => call.includes('hornhoof-beta_nodes') || call.includes('hornhoof-qwerty_nodes'))).toBe(false);
    expect(update.calls.some(call => call.includes(`host.docker.internal:${betaPort}`) || call.includes(`host.docker.internal:${corePort}`))).toBe(false);
  });

  it("keeps the company's own worker front when a neighbour's worker core says it is the same company", () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const joined = computer.runJoin([], { STUB_JOIN_BODY: body(core(COMPANY_A), plan(SUB_A, 'claude')) });
    expect(joined.code, joined.out).toBe(0);
    const home = join(computer.root, 'home-nwork');
    mkdirSync(home, { recursive: true });
    const neighbour = computer.runJoin([], {
      HOME: home, HORNHOOF_HOME: join(home, '.hornhoof'), HORNHOOF_DIR: join(home, 'hornhoof'),
      STUB_JOIN_BODY: body(`core hornhoof-nwork ${'N'.repeat(43)} 8080 ${COMPANY_A}`),
    });
    expect(neighbour.code, neighbour.out).toBe(0);
    const fronts = readFileSync(join(computer.portsDir, 'fronts'), 'utf8').split('\n');
    const portOf = (project: string) => fronts.find(line => line.startsWith(`${project}|`))!.split('|')[1];
    const coreDir = computer.folder('hornhoof-qwerty');
    const nworkDir = join(home, 'hornhoof-nwork');

    const update = install({
      args: ['worker'], tty: '', env: {
        HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_REAL_COMPOSE: '1', STUB_HOSTNAME: 'updater-qwerty',
        HORNHOOF_FROM_UPDATER: '1', HORNHOOF_UPDATER_REV: '2', HORNHOOF_WORKER_NODES: '1',
        HORNHOOF_SERVER_DIR: coreDir, HORNHOOF_PULLED: '1', HORNHOOF_NODE_REF: NEW_IMAGE, HORNHOOF_SERVER: '',
        STUB_CORES: `hornhoof-nwork:${nworkDir}:${portOf('hornhoof-nwork')} hornhoof-qwerty:${coreDir}:${portOf('hornhoof-qwerty')}`,
        STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_IMAGES: `${NODE_A}=${OLD_IMAGE}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`,
      },
    });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toContain(onNetwork('hornhoof-qwerty'));
    expect(update.calls.some(call => call.includes('hornhoof-nwork_nodes'))).toBe(false);
  });

  it('keeps the company address when a local core is installed but its front is stopped', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    olderCore(computer);
    const update = install({
      args: [],
      env: {
        HOME: computer.home, HORNHOOF_HOME: join(computer.home, '.hornhoof'), HORNHOOF_DIR: join(computer.home, 'hornhoof'),
        STUB_PORTS_DIR: computer.portsDir, STUB_CONTAINERS: `${NODE_A}=${SERVER}`,
        STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`,
      },
    });
    expect(update.code, update.out).toBe(0);
    expect(startOf(update.calls, NODE_A)).toBeDefined();
    expect(update.calls.filter(call => call.endsWith(' set-server'))).toEqual([]);
  });

  it('uses the registered company address for a worker node when no local front is running', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    const update = coreUpdate(computer, folder, {
      HORNHOOF_WORKER_NODES: '1', HORNHOOF_NODE_REF: NEW_IMAGE,
      STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_SERVERS: `${NODE_A}=http://host.docker.internal:8080`,
    });
    expect(update.code, update.out).toBe(0);
    expect(waitOf(update.calls, NODE_A)).toContain(`-e HORNHOOF_FRONT_URL=${SERVER}`);
    expect(update.calls).toContain(`stdin ${SERVER}`);
    expect(startOf(update.calls, NODE_A)).not.toContain('--network');
  });

  it('puts back the old node address if its replacement fails after moving to the local front', () => {
    const computer = makeComputer(LAN_ADDR_A, LAN_ROUTE_A);
    const folder = olderCore(computer);
    const update = coreUpdate(computer, folder, {
      STUB_CONTAINERS: `${NODE_A}=${SERVER}`, STUB_NODE_SERVERS: `${NODE_A}=${SERVER}`, STUB_NEW_NODE_STOPPED: NODE_A,
    });
    expect(update.code).not.toBe(0);
    expect(update.calls).toContain('stdin http://host.docker.internal:8080');
    const restoredAddress = update.calls.indexOf(`stdin ${SERVER}`);
    expect(restoredAddress).toBeGreaterThan(update.calls.indexOf(startOf(update.calls, NODE_A)));
    expect(update.calls.indexOf(`docker start ${NODE_A}`)).toBeGreaterThan(restoredAddress);
  });
});
