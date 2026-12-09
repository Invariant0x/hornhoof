import { describe, expect, it } from 'vitest';
import {
  CHECK_DISK_RESERVE_BYTES,
  DISK_BUDGETS,
  DISK_BUDGET_DEFAULT_BYTES,
  DISK_BUDGET_MIN_BYTES,
  DISK_MEASURE_VALID_MS,
  DiskBudgetBytes,
  admissionWords,
  admitWrite,
  budgetCeiling,
  budgetToResume,
  currentMeasure,
  DiskMeasure,
  hostReserve,
  measured,
  physicalUse,
  unavailable,
  type AdmitInput,
} from '../src/disk-admission.js';

const GB = 1_000_000_000;
const AT = new Date('2026-12-06T12:00:00.000Z');
const minutes = (n: number) => new Date(AT.getTime() + n * 60_000);

/* A machine with plenty of room everywhere: a 500 GB host, a 960 GB Docker disk and a 20 GB budget half used. */
const roomy = (over: Partial<AdmitInput> = {}): AdmitInput => ({
  budget: { limitBytes: 20 * GB, usedBytes: 10 * GB, reservedBytes: 0 },
  host: measured('host', 'hostMount', { total: 500 * GB, free: 200 * GB }, AT),
  dockerVm: measured('dockerVm', 'node', { total: 960 * GB, free: 560 * GB }, AT),
  hostReserveBytes: 25 * GB,
  vmThresholdBytes: 96 * GB,
  request: { bytes: GB, weight: 'heavy' },
  now: AT,
  ...over,
});

describe("a measure of one area of a machine's disk (#2374)", () => {
  it('keeps where it came from, when, and until when it counts, in whole bytes', () => {
    const host = measured('host', 'hostMount', { total: 500 * GB, free: 18 * GB }, AT);
    expect(host).toEqual({
      scope: 'host', source: 'hostMount', state: 'measured', totalBytes: 500 * GB, freeBytes: 18 * GB,
      measuredAt: '2026-12-06T12:00:00.000Z', validUntil: new Date(AT.getTime() + DISK_MEASURE_VALID_MS).toISOString(), why: null,
    });
    expect(DiskMeasure.parse(host)).toEqual(host);
    expect(DiskMeasure.safeParse({ ...host, freeBytes: -1 }).success).toBe(false);
    expect(DiskMeasure.safeParse({ ...host, freeBytes: 1.5 }).success).toBe(false);
  });

  it('tells a measure of zero free bytes, no measure and an outdated one apart', () => {
    const zero = measured('host', 'hostMount', { total: 500 * GB, free: 0 }, AT);
    const none = unavailable('host', 'hostMount', 'No folder of the host is mounted here.');
    const old = currentMeasure(measured('host', 'hostMount', { total: 500 * GB, free: 18 * GB }, AT), minutes(16));
    expect([zero.state, none.state, old.state]).toEqual(['measured', 'unavailable', 'expired']);
    expect(zero.freeBytes).toBe(0);
    expect(none).toMatchObject({ totalBytes: null, freeBytes: null, measuredAt: null, validUntil: null, why: 'No folder of the host is mounted here.' });
    /* An outdated measure keeps its figures for the screen. */
    expect(old).toMatchObject({ freeBytes: 18 * GB, measuredAt: '2026-12-06T12:00:00.000Z' });
    expect(currentMeasure(zero, minutes(15)).state).toBe('measured');
    expect(DiskMeasure.parse(none)).toEqual(none);
  });
});

describe('the budgets a machine owner chooses from', () => {
  it('offers 10 and 20 GB at a click, in decimal bytes, 20 GB until a company chooses', () => {
    expect(DISK_BUDGETS).toEqual([10 * GB, 20 * GB]);
    expect(DISK_BUDGET_MIN_BYTES).toBe(10 * GB);
    expect(DISK_BUDGET_DEFAULT_BYTES).toBe(20 * GB);
  });

  it('takes any whole number of bytes from 10 GB up, and nothing below, fractional or past what a number holds (#2488)', () => {
    for (const bytes of [10 * GB, 20 * GB, 50 * GB, 50 * GB + 1, Number.MAX_SAFE_INTEGER]) expect(DiskBudgetBytes.safeParse(bytes).success, `${bytes}`).toBe(true);
    for (const bytes of [0, 10 * GB - 1, -1, 25.5 * GB + 0.5, Number.MAX_SAFE_INTEGER + 1, Number.NaN, Infinity]) expect(DiskBudgetBytes.safeParse(bytes).success, `${bytes}`).toBe(false);
  });

  it('allows at most the disk less the computer\'s reserve, and always the 20 GB a company has by default', () => {
    expect(budgetCeiling(500 * GB, 25 * GB)).toBe(475 * GB);
    expect(budgetCeiling(30 * GB, 15 * GB), 'a small disk keeps the choices of 10 and 20 GB').toBe(20 * GB);
    expect(budgetCeiling(null, 15 * GB), 'a disk that was not measured lets nothing above the default in').toBe(20 * GB);
  });

  it('names the least budget that lets a company that takes more than its own start heavy work again at once', () => {
    /* A spent budget lets work in only a tenth below its limit, and the first check keeps 2 GB. */
    expect(CHECK_DISK_RESERVE_BYTES).toBe(2 * GB);
    expect(budgetToResume(50.1 * GB, 0)).toBe(58 * GB);
    expect(budgetToResume(50 * GB, 2 * GB)).toBe(60 * GB);
    const at = budgetToResume(50.1 * GB, 0);
    const spent = { budget: { limitBytes: 20 * GB, usedBytes: 50.1 * GB, reservedBytes: 0 } };
    const held = admitWrite(roomy({ ...spent, held: ['budget_exhausted'], request: { bytes: CHECK_DISK_RESERVE_BYTES, weight: 'heavy' } }));
    expect(held.status).toBe('stopped');
    expect(admitWrite(roomy({ budget: { ...spent.budget, limitBytes: at }, held: ['budget_exhausted'], request: { bytes: CHECK_DISK_RESERVE_BYTES, weight: 'heavy' } })).status).toBe('allowed');
    expect(admitWrite(roomy({ budget: { ...spent.budget, limitBytes: at - GB }, held: ['budget_exhausted'], request: { bytes: CHECK_DISK_RESERVE_BYTES, weight: 'heavy' } })).status).toBe('stopped');
  });

  it('lets heavy work in by a budget only up to what the disk allows as it is measured now, and up to 20 GB while no measure counts (Security #2488)', () => {
    /* A budget chosen while a 1 TB disk was measured: once that measure is gone or old, the reserve only warns, and the
       budget would be all that holds a company's heavy work back. */
    const chosen = { limitBytes: 900 * GB, usedBytes: 30 * GB, reservedBytes: 0 };
    const gone = admitWrite(roomy({ budget: chosen, host: unavailable('host', 'updater', 'no measure yet') }));
    expect(gone.status).toBe('stopped');
    expect(gone.reasons.find(r => r.code === 'budget_exhausted')).toMatchObject({ effect: 'stop', thresholdBytes: 20 * GB });
    expect(admitWrite(roomy({ budget: chosen, now: minutes(20) })).reasons.find(r => r.code === 'budget_exhausted')).toMatchObject({ effect: 'stop', thresholdBytes: 20 * GB });
    /* Held at that line, work comes back in below nine tenths of it, not of the budget chosen. */
    const near = { budget: { ...chosen, usedBytes: 19 * GB }, host: unavailable('host', 'updater', 'no measure yet') };
    expect(admitWrite(roomy(near)).reasons.find(r => r.code === 'budget_exhausted')).toBeUndefined();
    expect(admitWrite(roomy({ ...near, held: ['budget_exhausted'] })).reasons.find(r => r.code === 'budget_exhausted')).toMatchObject({ effect: 'stop', thresholdBytes: 20 * GB, resume: { usedAtMostBytes: 18 * GB } });
    /* A reserve raised after the budget was chosen lowers the line with it. */
    const terabyte = measured('host', 'hostMount', { total: 1000 * GB, free: 500 * GB }, AT);
    expect(admitWrite(roomy({ budget: { limitBytes: 950 * GB, usedBytes: 920 * GB, reservedBytes: 0 }, host: terabyte, hostReserveBytes: 100 * GB })).reasons).toEqual([
      expect.objectContaining({ code: 'budget_exhausted', effect: 'stop', thresholdBytes: 900 * GB }),
    ]);
    /* Within what the disk allows, the budget chosen stands. */
    expect(admitWrite(roomy({ budget: { limitBytes: 400 * GB, usedBytes: 300 * GB, reservedBytes: 0 }, host: terabyte, hostReserveBytes: 50 * GB })).status).toBe('allowed');
  });

  it('let the same use go on under 20 GB and stop heavy work under 10 GB', () => {
    const budget = { usedBytes: 9.5 * GB, reservedBytes: 0 };
    expect(admitWrite(roomy({ budget: { ...budget, limitBytes: 20 * GB } })).status).toBe('allowed');
    expect(admitWrite(roomy({ budget: { ...budget, limitBytes: 10 * GB } }))).toEqual({
      status: 'stopped',
      reasons: [{ code: 'budget_exhausted', scope: 'budget', effect: 'stop', actualBytes: 10.5 * GB, thresholdBytes: 10 * GB, resume: { usedAtMostBytes: 9 * GB } }],
    });
  });

  it('count what was let in but not written yet against the budget', () => {
    expect(admitWrite(roomy({ budget: { limitBytes: 20 * GB, usedBytes: 15 * GB, reservedBytes: 4.5 * GB } })).reasons.map(r => r.code)).toEqual(['budget_exhausted']);
  });
});

describe('the reserve of the host', () => {
  it('is a twentieth of the host disk, never less than 15 GB', () => {
    expect(hostReserve(200 * GB)).toBe(15 * GB);
    expect(hostReserve(494_384_795_648)).toBe(24_719_239_782);
  });

  it('stops new writes while the host is short, however much Docker has free', () => {
    const host = measured('host', 'hostMount', { total: 500 * GB, free: 21 * GB }, AT);
    expect(admitWrite(roomy({ host }))).toEqual({
      status: 'stopped',
      reasons: [{ code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 20 * GB, thresholdBytes: 25 * GB, resume: { freeAtLeastBytes: 27.5 * GB } }],
    });
  });

  it('counts a measured zero as a full host', () => {
    const host = measured('host', 'hostMount', { total: 500 * GB, free: 0 }, AT);
    expect(admitWrite(roomy({ host, request: { bytes: 0, weight: 'turn' } })).reasons).toEqual([
      { code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 0, thresholdBytes: 25 * GB, resume: { freeAtLeastBytes: 27.5 * GB } },
    ]);
  });
});

describe('a host or Docker disk that could not be measured', () => {
  it('lets the write go with a warning that names the area, and stops nothing on a guess', () => {
    const host = unavailable('host', 'hostMount', 'No folder of the host is mounted here.');
    expect(admitWrite(roomy({ host }))).toEqual({
      status: 'warning',
      reasons: [{ code: 'measure_unavailable', scope: 'host', effect: 'warn', actualBytes: null, thresholdBytes: 25 * GB, resume: { measured: true }, why: 'No folder of the host is mounted here.' }],
    });
  });

  it('does not stop on an outdated measure, however low, and says it is outdated', () => {
    const host = measured('host', 'hostMount', { total: 500 * GB, free: GB }, AT);
    const dockerVm = measured('dockerVm', 'node', { total: 960 * GB, free: 560 * GB }, minutes(20));
    expect(admitWrite(roomy({ host, dockerVm, now: minutes(20) }))).toEqual({
      status: 'warning',
      reasons: [{ code: 'measure_expired', scope: 'host', effect: 'warn', actualBytes: GB, thresholdBytes: 25 * GB, resume: { measured: true }, measuredAt: '2026-12-06T12:00:00.000Z' }],
    });
  });

  it("keeps the node's own threshold for Docker's disk", () => {
    const dockerVm = measured('dockerVm', 'node', { total: 960 * GB, free: 90 * GB }, AT);
    expect(admitWrite(roomy({ dockerVm })).reasons).toEqual([
      { code: 'vm_threshold', scope: 'dockerVm', effect: 'stop', actualBytes: 89 * GB, thresholdBytes: 96 * GB, resume: { freeAtLeastBytes: 105.6 * GB } },
    ]);
  });
});

describe('turns, short checks and heavy work', () => {
  const full = { limitBytes: 10 * GB, usedBytes: 10.5 * GB, reservedBytes: 0 };
  const lowVm = () => measured('dockerVm', 'node', { total: 960 * GB, free: 90 * GB }, AT);
  const shortHost = () => measured('host', 'hostMount', { total: 500 * GB, free: 10 * GB }, AT);
  const effects = (over: Partial<AdmitInput>) => (['turn', 'light', 'heavy'] as const).map(weight => admitWrite(roomy({ ...over, request: { bytes: 0, weight } })).status);

  it('lets turns and short checks go over the budget with a warning, and stops heavy work', () => {
    expect(effects({ budget: full })).toEqual(['warning', 'warning', 'stopped']);
    expect(admitWrite(roomy({ budget: full, request: { bytes: 0, weight: 'light' } })).reasons).toEqual([
      { code: 'budget_exhausted', scope: 'budget', effect: 'warn', actualBytes: 10.5 * GB, thresholdBytes: 10 * GB, resume: { usedAtMostBytes: 9 * GB } },
    ]);
  });

  it("keeps the node's rule for a short Docker disk: turns go on, checks and builds wait", () => {
    expect(effects({ dockerVm: lowVm() })).toEqual(['warning', 'stopped', 'stopped']);
  });

  it('stops everything that writes while the host is short', () => {
    expect(effects({ host: shortHost() })).toEqual(['stopped', 'stopped', 'stopped']);
  });
});

describe('two reasons at once', () => {
  /* The synthetic example of the contract: the budget and the host are both short. */
  const both = (over: Partial<AdmitInput> = {}) => roomy({
    budget: { limitBytes: 20 * GB, usedBytes: 19.5 * GB, reservedBytes: 0.4 * GB },
    host: measured('host', 'hostMount', { total: 494_384_795_648, free: 18 * GB }, AT),
    hostReserveBytes: 24_719_239_782,
    request: { bytes: 0.5 * GB, weight: 'heavy' },
    ...over,
  });

  it('names both, each with its area, what it measures, its threshold and what lets the write in again', () => {
    expect(admitWrite(both())).toEqual({
      status: 'stopped',
      reasons: [
        { code: 'budget_exhausted', scope: 'budget', effect: 'stop', actualBytes: 20.4 * GB, thresholdBytes: 20 * GB, resume: { usedAtMostBytes: 18 * GB } },
        { code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 17.5 * GB, thresholdBytes: 24_719_239_782, resume: { freeAtLeastBytes: 27_191_163_760 } },
      ],
    });
  });

  it('still stops on the host once the budget has room again', () => {
    const held = ['budget_exhausted', 'host_reserve'] as const;
    const after = admitWrite(both({ budget: { limitBytes: 20 * GB, usedBytes: 17 * GB, reservedBytes: 0 }, held: [...held] }));
    expect(after).toMatchObject({ status: 'stopped', reasons: [{ code: 'host_reserve' }] });
    expect(after.reasons).toHaveLength(1);
  });

  it('still stops on the budget once the host has room again', () => {
    const held = ['budget_exhausted', 'host_reserve'] as const;
    const after = admitWrite(both({ host: measured('host', 'hostMount', { total: 494_384_795_648, free: 40 * GB }, AT), held: [...held] }));
    expect(after).toMatchObject({ status: 'stopped', reasons: [{ code: 'budget_exhausted' }] });
    expect(after.reasons).toHaveLength(1);
  });

  it('lets the write in only once every reason that held it has its room back with a tenth to spare', () => {
    const held = ['budget_exhausted', 'host_reserve'];
    const justOver = { budget: { limitBytes: 20 * GB, usedBytes: 18.2 * GB, reservedBytes: 0 }, host: measured('host', 'hostMount', { total: 494_384_795_648, free: 26 * GB }, AT) };
    /* Under the line on both, but not by a tenth: still held, as long as it was held before. */
    expect(admitWrite(both({ ...justOver, request: { bytes: 0, weight: 'heavy' }, held })).status).toBe('stopped');
    expect(admitWrite(both({ ...justOver, request: { bytes: 0, weight: 'heavy' } })).status).toBe('allowed');
    const clear = { budget: { limitBytes: 20 * GB, usedBytes: 17.5 * GB, reservedBytes: 0 }, host: measured('host', 'hostMount', { total: 494_384_795_648, free: 30 * GB }, AT) };
    expect(admitWrite(both({ ...clear, request: { bytes: 0, weight: 'heavy' }, held }))).toEqual({ status: 'allowed', reasons: [] });
  });
});

describe('what the physical objects on a disk take', () => {
  it('counts an object two companies share once, as shared, and none of it in either company', () => {
    const use = physicalUse([
      { dev: 1, ino: 10, bytes: 4096, companyId: 'company-a', kind: 'buildCache' },
      { dev: 1, ino: 10, bytes: 4096, companyId: 'company-b', kind: 'buildCache' },
      { dev: 1, ino: 11, bytes: 8192, companyId: 'company-a', kind: 'workingCopies' },
      { dev: 1, ino: 12, bytes: 2048, companyId: null, kind: 'checkTemp' },
    ]);
    expect(use).toEqual({
      usedBytes: 4096 + 8192 + 2048,
      sharedBytes: 4096,
      unattributedBytes: 2048,
      byCompany: [{ companyId: 'company-a', kind: 'workingCopies', bytes: 8192 }],
    });
  });

  it('counts two links of one company to the same object once, as that company\'s', () => {
    expect(physicalUse([
      { dev: 2, ino: 7, bytes: 4096, companyId: 'company-a', kind: 'workingCopies' },
      { dev: 2, ino: 7, bytes: 4096, companyId: 'company-a', kind: 'workingCopies' },
    ])).toEqual({ usedBytes: 4096, sharedBytes: 0, unattributedBytes: 0, byCompany: [{ companyId: 'company-a', kind: 'workingCopies', bytes: 4096 }] });
  });

  it("lists each company's parts the biggest first, then by company and by kind", () => {
    expect(physicalUse([
      { dev: 3, ino: 1, bytes: 100, companyId: 'company-b', kind: 'workingCopies' },
      { dev: 3, ino: 2, bytes: 100, companyId: 'company-a', kind: 'workingCopies' },
      { dev: 3, ino: 3, bytes: 100, companyId: 'company-a', kind: 'recordings' },
      { dev: 3, ino: 4, bytes: 200, companyId: 'company-b', kind: 'checkTemp' },
    ]).byCompany).toEqual([
      { companyId: 'company-b', kind: 'checkTemp', bytes: 200 },
      { companyId: 'company-a', kind: 'recordings', bytes: 100 },
      { companyId: 'company-a', kind: 'workingCopies', bytes: 100 },
      { companyId: 'company-b', kind: 'workingCopies', bytes: 100 },
    ]);
  });

  it('keeps the same inode number on two devices apart', () => {
    expect(physicalUse([
      { dev: 1, ino: 5, bytes: 100, companyId: 'company-a', kind: 'recordings' },
      { dev: 2, ino: 5, bytes: 200, companyId: 'company-a', kind: 'recordings' },
    ]).usedBytes).toBe(300);
  });
});

describe('what the owner reads of a reason (#2374)', () => {
  const reason = (input: Partial<AdmitInput>) => admitWrite(roomy(input)).reasons[0]!;

  it('names the spent budget, what is used, the budget and what lets heavy work in again, in decimal GB', () => {
    expect(admissionWords(reason({ budget: { limitBytes: 10 * GB, usedBytes: 9.5 * GB, reservedBytes: 0 } }))).toBe(
      "Hornhoof's disk budget on this machine is spent: 10.5 GB used or let in, of a budget of 10 GB. Builds, full checks and new working copies wait until at most 9 GB is used: clean up, or choose a bigger budget on the machine's card, up to the size of its disk less the computer's reserve.",
    );
    expect(admissionWords(reason({ budget: { limitBytes: 20 * GB, usedBytes: 20 * GB, reservedBytes: 0 } }))).toBe(
      "Hornhoof's disk budget on this machine is spent: 21 GB used or let in, of a budget of 20 GB. Builds, full checks and new working copies wait until at most 18 GB is used: clean up, or choose a bigger budget on the machine's card, up to the size of its disk less the computer's reserve.",
    );
  });

  it("names the host's reserve with the free space, the reserve and what lets work start again", () => {
    expect(admissionWords(reason({ host: measured('host', 'hostMount', { total: 500 * GB, free: 21 * GB }, AT) }))).toBe(
      "The computer's own disk is short: 20 GB free after this write, and Hornhoof keeps 25 GB free there. No new turn, check or build starts until 27.5 GB is free on the computer; what runs goes on.",
    );
  });

  it("names Docker's threshold, keeping turns going", () => {
    expect(admissionWords(reason({ dockerVm: measured('dockerVm', 'node', { total: 960 * GB, free: 90 * GB }, AT) }))).toBe(
      "Docker's disk is short: 89 GB free after this write, and checks and builds need 96 GB free there. They wait until 105.6 GB is free; turns go on.",
    );
  });

  it('says what could not be measured, and that nothing stops for it', () => {
    expect(admissionWords(reason({ host: unavailable('host', 'hostMount', 'No folder of the host is mounted here; run install.sh again to mount it.') }))).toBe(
      "The computer's own disk could not be measured: No folder of the host is mounted here; run install.sh again to mount it. Work goes on, but Hornhoof cannot keep its reserve of 25 GB there until it can measure it.",
    );
    const old = measured('host', 'hostMount', { total: 500 * GB, free: GB }, AT);
    expect(admissionWords(reason({ host: old, dockerVm: measured('dockerVm', 'node', { total: 960 * GB, free: 560 * GB }, minutes(20)), now: minutes(20) }))).toBe(
      "The last measure of the computer's own disk is too old to count: 1 GB free at 2026-12-06T12:00:00.000Z. Work goes on until a new measure comes.",
    );
  });
});
