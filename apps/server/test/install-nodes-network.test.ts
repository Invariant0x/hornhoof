/* A computer's nodes reach their company's front over a Docker network of their own, whatever address either container
   has: only the front and those nodes are on it. */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { SERVER, SUB_A, SUB_B, install } from './install-script-helpers.js';
import { cidrsOverlap, LAN_ADDR_A, LAN_ROUTE_A, makeComputer } from './multi-company-computers.js';

const COMPOSE = fileURLToPath(new URL('../../../compose.yaml', import.meta.url));
const WORKER_COMPOSE = fileURLToPath(new URL('../../../compose.worker.yaml', import.meta.url));

const COMPANY_A = '0a0a0a0a-0000-4000-8000-00000000000a';
const COMPANY_B = '0b0b0b0b-0000-4000-8000-00000000000b';
const SERVER_B = 'https://b.example.test';
const core = (company: string, ticket = 'T') => `core hornhoof-qwerty ${ticket.repeat(43)} 8080 ${company}`;
const plan = (id: string, provider: string) => `${id} ${provider} node-key-aaaaaaaaaaaaaaaa`;
const body = (...lines: string[]) => lines.map(line => `${line}\\n`).join('');
const NODE_A = `hornhoof-claude-${SUB_A.slice(0, 8)}`;
const NODE_B = `hornhoof-codex-${SUB_B.slice(0, 8)}`;
const OLD_IMAGE = 'ghcr.io/invariant0x/hornhoof-node:before';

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
});
