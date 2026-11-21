import { spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';

const LIB = join(import.meta.dirname, '..', '..', 'updater', 'lib');
const IMAGE = 'ghcr.io/example/hornhoof';

const DOCKER = join(import.meta.dirname, 'updater-disk-docker');

const folders: string[] = [];
afterEach(() => {
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});

const id = (c: string) => `sha256:${c.repeat(64)}`;
const GB = 1024 ** 3;

type Computer = { images: string[]; containers?: string[]; refuse?: string[] };

function computer({ images, containers = [], refuse = [] }: Computer) {
  const dir = mkdtempSync(join(tmpdir(), 'hh-updater-disk-'));
  folders.push(dir);
  const bin = join(dir, 'bin'), state = join(dir, 'state'), server = join(dir, 'server');
  for (const made of [bin, state, join(server, 'backups')]) mkdirSync(made, { recursive: true });
  copyFileSync(DOCKER, join(bin, 'docker'));
  chmodSync(join(bin, 'docker'), 0o755);
  writeFileSync(join(state, 'images'), images.map(line => `${line}\n`).join(''));
  writeFileSync(join(state, 'containers'), containers.map(line => `${line}\n`).join(''));
  const pass = (script = 'disk_images') => {
    const r = spawnSync('bash', ['-c', `set -euo pipefail; . "${LIB}/disk.sh"; ${script}`], {
      encoding: 'utf8',
      env: { PATH: `${bin}:/usr/bin:/bin`, STUB_STATE: state, STUB_REFUSE: refuse.join(' '), IMAGE, NODE_IMAGE: `${IMAGE}-node`, UPDATER_IMAGE: `${IMAGE}-updater`, SERVER_DIR: server },
    });
    return { code: r.status, out: r.stdout + r.stderr };
  };
  const left = () => readFileSync(join(state, 'images'), 'utf8').trim().split('\n').filter(Boolean).map(line => line.split('|')[0]);
  const calls = () => readFileSync(join(state, 'calls'), 'utf8');
  return { pass, left, calls, server };
}

/* Four builds of the app, oldest first; the node's image of the oldest; someone's own image, and a database's. */
const builds = () => [
  `${id('1')}|2026-01-01T10:00:00Z|${2 * GB}|${IMAGE}:0.37.0,${IMAGE}@sha256:${'a'.repeat(64)}`,
  `${id('2')}|2026-01-08T10:00:00Z|${2 * GB}|${IMAGE}@sha256:${'b'.repeat(64)}`,
  `${id('3')}|2026-01-15T10:00:00Z|${2 * GB}|${IMAGE}:0.39.0`,
  `${id('4')}|2026-01-22T10:00:00Z|${2 * GB}|${IMAGE}:0.40.0`,
  `${id('5')}|2026-01-01T10:00:00Z|${GB}|${IMAGE}-node:0.37.0`,
  `${id('6')}|2025-06-01T10:00:00Z|${GB}|someone/tool:latest`,
  `${id('7')}|2025-06-01T10:00:00Z|${GB}|postgres:17`,
];

describe("the updater's care of Docker's disk: old images", () => {
  it("removes the builds of Hornhoof's images that no container uses, beyond the running one and the one before it, and says how much went", () => {
    const c = computer({ images: builds(), containers: [`c4|${id('4')}`] });
    const r = c.pass();
    expect(r.code).toBe(0);
    expect(c.left().sort()).toEqual([id('3'), id('4'), id('5'), id('6'), id('7')]);
    expect(r.out).toContain('Removed 2 old images of Hornhoof, 4.0 GB.');
  });

  it("keeps an image a container uses, running or stopped, however old, and someone else's images and repositories", () => {
    const c = computer({ images: builds(), containers: [`c4|${id('4')}`, `old|${id('1')}`, `t|${id('6')}`] });
    expect(c.pass().code).toBe(0);
    expect(c.left()).toEqual(expect.arrayContaining([id('1'), id('3'), id('4'), id('5'), id('6'), id('7')]));
    expect(c.left()).not.toContain(id('2'));
    expect(c.calls()).not.toMatch(/rmi (-f|--force)/);
    expect(c.calls()).not.toMatch(/rmi .*(someone|postgres)/);
  });

  it('keeps the two newest of each of its repositories, the node\'s and the updater\'s too, with no container on any', () => {
    const c = computer({ images: builds() });
    expect(c.pass().code).toBe(0);
    expect(c.left().sort()).toEqual([id('3'), id('4'), id('5'), id('6'), id('7')]);
  });

  it('goes on when Docker refuses one, as when a container started on it meanwhile, and never forces it', () => {
    const c = computer({ images: builds(), refuse: [id('1')] });
    const r = c.pass();
    expect(r.code).toBe(0);
    expect(c.left()).toContain(id('1'));
    expect(c.left()).not.toContain(id('2'));
    expect(c.calls()).not.toMatch(/rmi (-f|--force)/);
    expect(r.out).toContain('Removed 1 old image of Hornhoof, 2.0 GB.');
  });

  it('removes no image while this updater runs an update, which may go back to any of them', () => {
    const c = computer({ images: builds() });
    writeFileSync(join(c.server, 'backups', 'update.json'), '{}');
    expect(c.pass().code).toBe(0);
    expect(c.left()).toHaveLength(builds().length);
  });
});

describe("the updater's care of Docker's disk: how often", () => {
  const looks = (calls: string) => calls.split('\n').filter(line => line.startsWith('docker ps -aq')).length;

  it('looks once an hour however often its loop comes round', () => {
    const c = computer({ images: builds() });
    expect(c.pass('disk_care; disk_care').code).toBe(0);
    expect(looks(c.calls())).toBe(1);
    expect(c.left()).not.toContain(id('1'));
  });

  it('looks again once the time has passed', () => {
    const c = computer({ images: builds() });
    expect(c.pass('DISK_EVERY=0; disk_care; disk_care').code).toBe(0);
    expect(looks(c.calls())).toBe(2);
  });
});
