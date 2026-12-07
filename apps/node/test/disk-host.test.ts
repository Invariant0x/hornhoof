import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { HOST_DISK_FILE, readHostDisk } from '../src/disk/host.js';

const GB = 1_000_000_000;
const AT = new Date('2026-12-06T12:00:00.000Z');
const folders: string[] = [];
const folder = () => {
  const made = mkdtempSync(join(tmpdir(), 'disk-host-'));
  folders.push(made);
  return made;
};
afterEach(() => {
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});
const shared = (content: string) => {
  const dir = folder();
  writeFileSync(join(dir, HOST_DISK_FILE), content);
  return dir;
};

describe("the computer's own disk, as the updater measured it (#2374)", () => {
  it('takes the total and free bytes the updater read of the install folder, from the time it read them', () => {
    const dir = shared(JSON.stringify({ at: '2026-12-06T11:58:00.000Z', total: 494_384_795_648, free: 21 * GB }));
    expect(readHostDisk(dir, AT)).toEqual({
      scope: 'host', source: 'hostMount', state: 'measured', totalBytes: 494_384_795_648, freeBytes: 21 * GB,
      measuredAt: '2026-12-06T11:58:00.000Z', validUntil: '2026-12-06T12:13:00.000Z', why: null,
    });
  });

  it('says how to put it right where the installation shares no disk volume yet, or its updater measured nothing', () => {
    expect(readHostDisk(null, AT)).toMatchObject({ state: 'unavailable', totalBytes: null, freeBytes: null, why: expect.stringContaining('run install.sh again') });
    expect(readHostDisk(join(folder(), 'gone'), AT)).toMatchObject({ state: 'unavailable', why: expect.stringContaining('hornhoof-disk') });
    expect(readHostDisk(folder(), AT)).toMatchObject({ state: 'unavailable', why: expect.stringContaining('updater') });
  });

  it("passes on the updater's own reason when it could not read the folder", () => {
    const dir = shared(JSON.stringify({ at: '2026-12-06T11:58:00.000Z', why: 'The install folder is not mounted in the updater.' }));
    expect(readHostDisk(dir, AT)).toMatchObject({ state: 'unavailable', why: 'The install folder is not mounted in the updater.' });
  });

  it('takes no broken, linked, future or impossible measure for one', () => {
    const bad = [
      '{not json',
      JSON.stringify({ at: '2026-12-06T12:30:00.000Z', total: 500 * GB, free: 20 * GB }),
      JSON.stringify({ at: '2026-12-06T11:58:00.000Z', total: 500 * GB, free: -1 }),
      JSON.stringify({ at: '2026-12-06T11:58:00.000Z', total: 0, free: 0 }),
    ];
    for (const content of bad) expect(readHostDisk(shared(content), AT)).toMatchObject({ state: 'unavailable' });
    const linked = folder();
    writeFileSync(join(linked, 'elsewhere.json'), JSON.stringify({ at: '2026-12-06T11:58:00.000Z', total: 500 * GB, free: 20 * GB }));
    symlinkSync(join(linked, 'elsewhere.json'), join(linked, HOST_DISK_FILE));
    expect(readHostDisk(linked, AT)).toMatchObject({ state: 'unavailable' });
  });

  it('keeps an old measure with its figures, which admission takes for outdated', () => {
    const dir = shared(JSON.stringify({ at: '2026-12-06T11:30:00.000Z', total: 500 * GB, free: 20 * GB }));
    expect(readHostDisk(dir, AT)).toMatchObject({ state: 'measured', freeBytes: 20 * GB, validUntil: '2026-12-06T11:45:00.000Z' });
  });
});
