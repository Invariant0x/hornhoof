import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Machines } from '../src/screens/Machines';
import { machineRows } from '../src/screens/machine-rows';
import type { BuiltinView, CleanupPlanView, CleanupResultView, DiskAdmissionView, DiskMeasureView, DiskReasonView, MachineDiskView, MachineView, Me } from '../src/types';
import { diskAdmissionTrouble } from '../src/ui/MachineDiskResources';
import { MACHINES, ME, mockApi, SUBS } from './api-mock';

const GB = 1_000_000_000;
const gb = (n: number) => Math.round(n * GB);

function measure(scope: 'host' | 'dockerVm', total: number | null, free: number | null, over: Partial<DiskMeasureView> = {}): DiskMeasureView {
  const source = scope === 'host' ? 'hostMount' : 'node';
  const missing = total === null || free === null;
  return {
    scope,
    source,
    state: missing ? 'unavailable' : 'measured',
    totalBytes: missing ? null : total,
    freeBytes: missing ? null : free,
    measuredAt: missing ? null : '2026-12-06T16:30:00.000Z',
    validUntil: missing ? null : '2026-12-06T16:45:00.000Z',
    why: missing ? 'Mount the installation folder read-only with install.sh.' : null,
    ...over,
  };
}

function admission(reasons: DiskReasonView[]): DiskAdmissionView {
  if (reasons.some(r => r.effect === 'stop')) return { status: 'stopped', reasons };
  return { status: reasons.length > 0 ? 'warning' : 'allowed', reasons };
}

function allWeights(reasons: DiskReasonView[]) {
  const turn = admission(reasons.map(r => (r.code === 'host_reserve' ? r : { ...r, effect: 'warn' })));
  const light = admission(reasons.map(r => (r.code === 'host_reserve' || r.code === 'vm_threshold' ? r : { ...r, effect: 'warn' })));
  const heavy = admission(reasons);
  return { turn, light, heavy };
}

function baseDisk(over: Partial<MachineDiskView> = {}): MachineDiskView {
  return {
    budget: {
      limitBytes: gb(20),
      usedBytes: gb(12),
      reservedBytes: 0,
      sharedBytes: gb(1.2),
      unattributedBytes: gb(0.6),
      installations: [
        { id: 'inst-a', name: 'Installation A', bytes: gb(6) },
        { id: 'inst-b', name: 'Installation B', bytes: gb(4.2) },
      ],
      byCompany: [
        { companyId: 'c-north', companyName: 'North Studio', kind: 'workingCopies', bytes: gb(4.6) },
        { companyId: 'c-north', companyName: 'North Studio', kind: 'buildCache', bytes: gb(1.4) },
        { companyId: 'c-field', companyName: 'Field Lab', kind: 'backups', bytes: gb(2.4) },
        { companyId: 'c-field', companyName: 'Field Lab', kind: 'images', bytes: gb(1.8) },
      ],
      growth: { companyId: 'c-north', companyName: 'North Studio', kind: 'workingCopies', deltaBytes: gb(1.2) },
    },
    hostReserveBytes: gb(15),
    measures: {
      host: measure('host', gb(500), gb(230)),
      dockerVm: measure('dockerVm', gb(160), gb(108)),
    },
    admission: allWeights([]),
    fileAreas: [
      { id: 'fa-1', name: 'North Studio', usedBytes: gb(2.4), limitBytes: gb(8) },
      { id: 'fa-2', name: 'Field Lab', usedBytes: gb(1.6), limitBytes: gb(6) },
    ],
    permissions: { diskBudget: true, diskMeasure: true, diskClean: true },
    ...over,
  };
}

function machineWithDisk(disk: MachineDiskView | null, over: Partial<MachineView> = {}): MachineView {
  const base = MACHINES[0]!;
  if (!disk) return { ...base, disk: null, ...over };
  /* Populate Neo's v1.2 wire format (load.disk.machine + diskUse) alongside disk when not overridden. */
  const report = {
    total: disk.measures.host.totalBytes ?? gb(500),
    free: disk.measures.host.freeBytes ?? gb(230),
    threshold: disk.hostReserveBytes,
    parts: {},
    low: null,
    cleaned: [],
    machine: {
      budget: {
        limitBytes: disk.budget.limitBytes,
        usedBytes: disk.budget.usedBytes,
        reservedBytes: disk.budget.reservedBytes,
      },
      hostReserveBytes: disk.hostReserveBytes,
      heldSince: disk.heldSince ?? null,
      measures: disk.measures,
      admission: disk.admission,
    },
  };
  const diskUse = {
    usedBytes: disk.budget.usedBytes,
    reservedBytes: disk.budget.reservedBytes,
    sharedBytes: disk.budget.sharedBytes ?? 0,
    unattributedBytes: disk.budget.unattributedBytes ?? 0,
    byCompany: disk.budget.byCompany ?? [],
    ...(disk.budget.installations ? { installations: disk.budget.installations } : {}),
    ...(disk.budget.growth !== undefined ? { growth: disk.budget.growth } : {}),
    ...(disk.budget.partial !== undefined ? { partial: disk.budget.partial } : {}),
  };
  return {
    ...base,
    load: base.load ? { ...base.load, disk: report as unknown as NonNullable<MachineView['load']>['disk'] } : null,
    diskUse,
    disk,
    ...over,
  };
}

async function openResourcesCard(): Promise<HTMLElement> {
  await screen.findByRole('table');
  fireEvent.click(screen.getByRole('button', { name: /^(Open the card of |Открыть карточку )dev-laptop$/ }));
  const card = screen.getByRole('article', { name: 'dev-laptop' });
  fireEvent.click(within(card).getByRole('tab', { name: /^(Resources|Ресурсы)(, |$)/ }));
  return card;
}

const region = (card: HTMLElement, name: string) => within(card).getByRole('region', { name });
const HEAVY_HEADING = 'Builds, full checks and new working copies wait. Turns and short checks go on.';
const CHECKS_HEADING = 'Checks and builds wait. Turns go on.';

/* A deferred reply, so a test sees the screen while a request is still out. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(r => { resolve = r; });
  return { promise, resolve };
}
const factValue = (part: HTMLElement, label: string) => within(part).getByText(label, { selector: 'dt, dt span, dt bdi' }).closest('dt')!.nextElementSibling?.textContent ?? '';

afterEach(() => localStorage.clear());

describe('MachineDiskResources (#2375)', () => {
  it('shows host reserve stop with separate Docker VM free space and separate used vs reserved budget bytes in decimal GB', async () => {
    const hostStop: DiskReasonView = {
      code: 'host_reserve',
      scope: 'host',
      effect: 'stop',
      actualBytes: gb(9),
      thresholdBytes: gb(10),
      resume: { freeAtLeastBytes: gb(11) },
    };
    const disk = baseDisk({
      budget: {
        ...baseDisk().budget,
        limitBytes: gb(20),
        usedBytes: gb(13),
        reservedBytes: gb(2),
      },
      hostReserveBytes: gb(10),
      measures: {
        host: measure('host', gb(500), gb(9)),
        dockerVm: measure('dockerVm', gb(160), gb(150)),
      },
      admission: allWeights([hostStop]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(disk)], builtin: null }],
    });

    render(<Machines me={ME} />);
    const card = await openResourcesCard();

    const status = within(card).getByText('New disk-writing operations paused').closest('[role="status"]') as HTMLElement;
    expect(status).toHaveTextContent(/9\s*GB/);
    expect(status).toHaveTextContent(/10\s*GB/);
    expect(status).toHaveTextContent(/11\s*GB/);

    const host = region(card, 'Host disk');
    expect(factValue(host, 'Used')).toMatch(/491\s*GB/);
    expect(factValue(host, 'Available')).toMatch(/9\s*GB/);
    expect(factValue(host, 'Host reserve')).toMatch(/10\s*GB/);

    const vm = region(card, 'Docker VM disk');
    expect(factValue(vm, 'Used')).toMatch(/10\s*GB/);
    expect(factValue(vm, 'Available')).toMatch(/150\s*GB/);

    const budget = region(card, 'Physical disk budget for this machine');
    expect(factValue(budget, 'Used of budget')).toMatch(/13\s*GB.*2\s*GB.*20\s*GB/);
  });

  it('renders Russian copy without letter yo or em dashes', async () => {
    localStorage.setItem('hh-lang', 'ru');
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(baseDisk())], builtin: null }],
    });

    render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
    const card = await openResourcesCard();
    expect(region(card, 'Диск хоста')).toBeInTheDocument();
    expect(region(card, 'Диск Docker VM')).toBeInTheDocument();
    expect(region(card, 'Бюджет физического диска машины')).toBeInTheDocument();
    expect(region(card, 'Расход Hornhoof на этой машине')).toBeInTheDocument();
    expect(region(card, 'Файловые области компаний')).toBeInTheDocument();
    expect(region(card, 'Очистка')).toBeInTheDocument();
    expect(card.textContent).not.toMatch(/[ёЁ\u2014]/);
  });

  it('distinguishes measured zero bytes, unavailable host reading with why, and expired reading with last figures', async () => {
    /* 1. Measured 0 bytes free is 0 GB, never No reading. */
    const zeroDisk = baseDisk({
      measures: {
        host: measure('host', gb(500), 0),
        dockerVm: measure('dockerVm', gb(160), 0),
      },
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(zeroDisk)], builtin: null }],
    });
    const r1 = render(<Machines me={ME} />);
    const cardZero = await openResourcesCard();
    expect(factValue(region(cardZero, 'Host disk'), 'Available')).toBe('0\u00A0GB');
    expect(factValue(region(cardZero, 'Host disk'), 'Used')).toBe('500\u00A0GB');
    expect(factValue(region(cardZero, 'Docker VM disk'), 'Available')).toBe('0\u00A0GB');
    r1.unmount();

    /* 2. Unavailable host reading shows No reading and why, while VM and physical usage keep their figures. */
    const unavailableReason: DiskReasonView = {
      code: 'measure_unavailable',
      scope: 'host',
      effect: 'warn',
      actualBytes: null,
      thresholdBytes: gb(15),
      resume: { measured: true },
      why: 'Mount the installation folder read-only with install.sh.',
    };
    const unavailDisk = baseDisk({
      measures: {
        host: measure('host', null, null),
        dockerVm: measure('dockerVm', gb(160), gb(108)),
      },
      admission: allWeights([unavailableReason]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(unavailDisk)], builtin: null }],
    });
    const r2 = render(<Machines me={ME} />);
    const cardUnavail = await openResourcesCard();
    const hostUnavail = region(cardUnavail, 'Host disk');
    expect(factValue(hostUnavail, 'Used')).toBe('No reading');
    expect(factValue(hostUnavail, 'Available')).toBe('No reading');
    expect(factValue(hostUnavail, 'Host reserve')).toMatch(/15\s*GB/);
    expect(within(hostUnavail).getByText(/install\.sh/)).toBeInTheDocument();
    expect(factValue(region(cardUnavail, 'Docker VM disk'), 'Available')).toBe('108\u00A0GB');
    expect(factValue(region(cardUnavail, 'Hornhoof usage on this machine'), "Counted in this company's budget")).toBe('12\u00A0GB');
    r2.unmount();

    /* 3. Expired reading keeps last figures with expired marker and warns without stopping. */
    const expiredReason: DiskReasonView = {
      code: 'measure_expired',
      scope: 'host',
      effect: 'warn',
      actualBytes: gb(18),
      thresholdBytes: gb(15),
      resume: { measured: true },
      measuredAt: '2026-12-06T16:00:00.000Z',
    };
    const expiredDisk = baseDisk({
      measures: {
        host: measure('host', gb(500), gb(18), { state: 'expired', measuredAt: '2026-12-06T16:00:00.000Z', validUntil: '2026-12-06T16:15:00.000Z' }),
        dockerVm: measure('dockerVm', gb(160), gb(108)),
      },
      admission: allWeights([expiredReason]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(expiredDisk)], builtin: null }],
    });
    render(<Machines me={ME} />);
    const cardExpired = await openResourcesCard();
    const hostExpired = region(cardExpired, 'Host disk');
    expect(factValue(hostExpired, 'Available')).toMatch(/18\s*GB/);
    expect(within(cardExpired).queryByText('New disk-writing operations paused')).not.toBeInTheDocument();
    expect(within(hostExpired).getByText(/expired|outdated|old/i)).toBeInTheDocument();
  });

  it('handles both resolution orders when budget and host reserve block simultaneously, resuming only once server confirms all conditions', async () => {
    const budgetStop: DiskReasonView = {
      code: 'budget_exhausted',
      scope: 'budget',
      effect: 'stop',
      actualBytes: gb(20.4),
      thresholdBytes: gb(20),
      resume: { usedAtMostBytes: gb(18) },
    };
    const hostStop: DiskReasonView = {
      code: 'host_reserve',
      scope: 'host',
      effect: 'stop',
      actualBytes: gb(17.5),
      thresholdBytes: gb(24.8),
      resume: { freeAtLeastBytes: gb(27.3) },
    };

    /* Order 1: both -> budget cleared (host_reserve stays) -> host cleared (allowed). */
    let current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(19.9), reservedBytes: gb(0.5) },
      hostReserveBytes: gb(24.8),
      measures: { host: measure('host', gb(496), gb(17.5)), dockerVm: measure('dockerVm', gb(960), gb(560)) },
      admission: allWeights([budgetStop, hostStop]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => [200, { machines: [machineWithDisk(current)], builtin: null }],
      'POST /api/machines/m1/disk-measure': () => [200, { ok: true }],
    });

    const r1 = render(<Machines me={ME} />);
    const card1 = await openResourcesCard();
    const status1 = within(card1).getByText('New disk-writing operations paused').closest('[role="status"]') as HTMLElement;
    expect(status1).toHaveTextContent(/20\.4\s*GB/);
    expect(status1).toHaveTextContent(/18\s*GB/);
    expect(status1).toHaveTextContent(/17\.5\s*GB/);
    expect(status1).toHaveTextContent(/27\.3\s*GB/);

    current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(14), reservedBytes: 0 },
      hostReserveBytes: gb(24.8),
      measures: { host: measure('host', gb(496), gb(17.5)), dockerVm: measure('dockerVm', gb(960), gb(560)) },
      admission: allWeights([hostStop]),
    });
    fireEvent.click(within(region(card1, 'Host disk')).getByRole('button', { name: 'Refresh host reading' }));
    await waitFor(() => expect(within(card1).getByText('New disk-writing operations paused').closest('[role="status"]')).not.toHaveTextContent(/20\.4\s*GB/));
    expect(within(card1).getByText('New disk-writing operations paused').closest('[role="status"]')).toHaveTextContent(/17\.5\s*GB/);

    current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(14), reservedBytes: 0 },
      hostReserveBytes: gb(24.8),
      measures: { host: measure('host', gb(496), gb(30)), dockerVm: measure('dockerVm', gb(960), gb(560)) },
      admission: allWeights([]),
    });
    fireEvent.click(within(region(card1, 'Host disk')).getByRole('button', { name: 'Refresh host reading' }));
    await waitFor(() => expect(within(card1).getByText('Normal')).toBeInTheDocument());
    r1.unmount();

    /* Order 2: both -> host cleared (budget_exhausted stays) -> budget cleared (allowed). */
    current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(19.9), reservedBytes: gb(0.5) },
      hostReserveBytes: gb(24.8),
      measures: { host: measure('host', gb(496), gb(17.5)), dockerVm: measure('dockerVm', gb(960), gb(560)) },
      admission: allWeights([budgetStop, hostStop]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => [200, { machines: [machineWithDisk(current)], builtin: null }],
      'POST /api/machines/m1/disk-measure': () => [200, { ok: true }],
    });
    render(<Machines me={ME} />);
    const card2 = await openResourcesCard();
    expect(within(card2).getByText('New disk-writing operations paused')).toBeInTheDocument();

    current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(19.9), reservedBytes: gb(0.5) },
      hostReserveBytes: gb(24.8),
      measures: { host: measure('host', gb(496), gb(30)), dockerVm: measure('dockerVm', gb(960), gb(560)) },
      admission: allWeights([budgetStop]),
    });
    fireEvent.click(within(region(card2, 'Host disk')).getByRole('button', { name: 'Refresh host reading' }));
    /* Only builds and full checks wait for the budget: the heading says so, never that all writing is paused. */
    const heavyOnly = await within(card2).findByText(HEAVY_HEADING);
    expect(within(card2).queryByText('New disk-writing operations paused')).not.toBeInTheDocument();
    expect(heavyOnly.closest('[role="status"]')).not.toHaveTextContent(/17\.5\s*GB/);
    expect(heavyOnly.closest('[role="status"]')).toHaveTextContent(/20\.4\s*GB/);
  });

  it('enforces separate server permissions for budget, host measure refresh, cleanup, and view-only access', async () => {
    /* Only diskBudget right */
    const onlyBudget = baseDisk({ permissions: { diskBudget: true, diskMeasure: false, diskClean: false } });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(onlyBudget)], builtin: null }],
    });
    const r1 = render(<Machines me={ME} />);
    const c1 = await openResourcesCard();
    expect(within(c1).getByRole('button', { name: 'Save' })).toBeInTheDocument();
    expect(within(c1).queryByRole('button', { name: 'Refresh host reading' })).not.toBeInTheDocument();
    expect(within(c1).queryByRole('button', { name: 'Preview cleanup' })).not.toBeInTheDocument();
    r1.unmount();

    /* Only diskMeasure right via string permission list */
    const onlyMeasure = baseDisk({ permissions: ['machine.diskMeasure'] });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(onlyMeasure)], builtin: null }],
    });
    const r2 = render(<Machines me={ME} />);
    const c2 = await openResourcesCard();
    expect(within(c2).queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    expect(within(c2).getByRole('button', { name: 'Refresh host reading' })).toBeInTheDocument();
    expect(within(c2).queryByRole('button', { name: 'Preview cleanup' })).not.toBeInTheDocument();
    r2.unmount();

    /* View-only reader: hides installations, company/type breakdowns, company file areas, and action buttons */
    const hostStop: DiskReasonView = {
      code: 'host_reserve',
      scope: 'host',
      effect: 'stop',
      actualBytes: gb(13),
      thresholdBytes: gb(15),
      resume: { freeAtLeastBytes: gb(16.5) },
    };
    /* The viewer gets every figure an owner gets, so only the view-only code can hide them. */
    const readerDisk = baseDisk({
      viewOnly: true,
      admission: allWeights([hostStop]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(readerDisk)], builtin: null }],
    });
    render(<Machines me={ME} />);
    const c3 = await openResourcesCard();
    expect(within(c3).getByText('View only')).toBeInTheDocument();
    expect(within(c3).getByText('Contact the machine owner to resolve this.')).toBeInTheDocument();
    expect(within(c3).queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    expect(within(c3).queryByRole('button', { name: 'Refresh host reading' })).not.toBeInTheDocument();
    expect(within(c3).queryByText('Installation A')).not.toBeInTheDocument();
    expect(within(c3).queryByText('North Studio')).not.toBeInTheDocument();
    expect(within(c3).queryByText('By company')).not.toBeInTheDocument();
    expect(within(c3).queryByText('By data type')).not.toBeInTheDocument();
    expect(within(c3).queryByRole('region', { name: 'Company file areas' })).not.toBeInTheDocument();
    expect(within(c3).queryByRole('region', { name: 'Cleanup' })).not.toBeInTheDocument();
  });

  it('saves 10 or 20 GB budget, preserves draft and marks field invalid on error, and keeps focus on Save after success', async () => {
    let failSave = true;
    let savedLimit = gb(20);
    const calls = mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => [200, { machines: [machineWithDisk(baseDisk({ budget: { ...baseDisk().budget, limitBytes: savedLimit } }))], builtin: null }],
      'PATCH /api/machines/m1/disk-budget': body => {
        if (failSave) return [503, { error: { code: 'unavailable', message: 'Could not save budget right now. Try again.' } }];
        savedLimit = (body as { limitBytes: number }).limitBytes;
        return [202, { told: 1 }];
      },
    });
    const patches = () => calls.filter(c => c.method === 'PATCH');

    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const budgetBlock = region(card, 'Physical disk budget for this machine');
    const select = within(budgetBlock).getByLabelText('New budget') as HTMLSelectElement;
    const save = within(budgetBlock).getByRole('button', { name: 'Save' });

    fireEvent.change(select, { target: { value: String(gb(10)) } });
    fireEvent.click(save);

    await waitFor(() => expect(select).toHaveAttribute('aria-invalid', 'true'));
    expect(select.value).toBe(String(gb(10)));
    expect(within(budgetBlock).getByRole('alert')).toBeInTheDocument();
    expect(document.activeElement).toBe(save);

    failSave = false;
    fireEvent.click(save);
    fireEvent.click(save);
    await waitFor(() => expect(within(budgetBlock).getByText('Machine budget saved.')).toBeInTheDocument());
    expect(select).not.toHaveAttribute('aria-invalid');
    expect(select.value).toBe(String(gb(10)));
    expect(document.activeElement).toBe(save);
    /* One request for the failed save and one for the second, whatever the double click: only the budget, in bytes. */
    expect(patches().map(c => c.body)).toEqual([{ limitBytes: gb(10) }, { limitBytes: gb(10) }]);
  });

  it("offers another size of whole GB from 10 up to the computer's disk less its reserve, and sends it in bytes (#2488)", async () => {
    let limit = gb(20);
    const calls = mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => [200, { machines: [machineWithDisk(baseDisk({ budget: { ...baseDisk().budget, limitBytes: limit } }))], builtin: null }],
      'PATCH /api/machines/m1/disk-budget': body => {
        limit = (body as { limitBytes: number }).limitBytes;
        return [202, { told: 1 }];
      },
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const budgetBlock = region(card, 'Physical disk budget for this machine');
    const select = within(budgetBlock).getByLabelText('New budget') as HTMLSelectElement;
    const save = within(budgetBlock).getByRole('button', { name: 'Save' });
    expect([...select.options].map(o => o.textContent?.replace(/\u00A0/g, ' '))).toEqual(['10 GB', '20 GB', 'Another size...']);
    expect(within(budgetBlock).queryByLabelText('Budget in whole GB')).not.toBeInTheDocument();

    fireEvent.change(select, { target: { value: 'other' } });
    const size = within(budgetBlock).getByLabelText('Budget in whole GB') as HTMLInputElement;
    expect(size.value, 'it starts at the budget the company has').toBe('20');
    expect(within(budgetBlock).getByText(/Whole numbers from 10\sGB to 485\sGB: the size of the computer's disk less its reserve\./)).toBeInTheDocument();
    for (const wrong of ['9', '486', '12.5', '', '5e1', '-20', ' ']) {
      fireEvent.change(size, { target: { value: wrong } });
      expect(save, `"${wrong}" is no budget`).toBeDisabled();
      expect(size).toHaveAttribute('aria-invalid', 'true');
    }
    fireEvent.change(size, { target: { value: '485' } });
    expect(save).toBeEnabled();
    expect(size).not.toHaveAttribute('aria-invalid');
    fireEvent.change(size, { target: { value: ' 55 ' } });
    fireEvent.click(save);
    expect(calls.filter(c => c.method === 'PATCH').map(c => c.body), 'whole bytes, from the GB typed').toEqual([{ limitBytes: gb(55) }]);

    /* The machine's report carries it: the list holds it as the budget the company has, beside the quick choices. */
    expect(await within(budgetBlock).findByText('Machine budget saved.')).toBeInTheDocument();
    expect(([...select.options].map(o => o.value))).toEqual([String(gb(10)), String(gb(20)), String(gb(55)), 'other']);
    expect(select.value).toBe(String(gb(55)));
  });

  it("says what a company that takes more than its budget uses, of how much, and the size that lets work in again, which it offers to type (#2488)", async () => {
    const stop: DiskReasonView = { code: 'budget_exhausted', scope: 'budget', effect: 'stop', actualBytes: gb(50.1), thresholdBytes: gb(20), resume: { usedAtMostBytes: gb(18) } };
    const disk = baseDisk({ budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(50.1), reservedBytes: 0 }, admission: allWeights([stop]) });
    const calls = mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(disk)], builtin: null }],
      'PATCH /api/machines/m1/disk-budget': [202, { told: 1 }],
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const budgetBlock = region(card, 'Physical disk budget for this machine');
    expect(within(budgetBlock).getByText(/This company already uses 50\.1\sGB here, more than its budget of 20\sGB\. Choose 58\sGB or more to start builds and full checks again at once, or free space\./)).toBeInTheDocument();
    expect(within(card).getAllByText(/Physical usage has reached the applied machine budget: 50\.1\sGB used, 20\sGB limit/).length).toBeGreaterThan(0);
    expect(within(card).getAllByText(/Free physical disk space or choose a bigger budget for this company below/).length, 'the way out is the choice below').toBeGreaterThan(0);
    fireEvent.change(within(budgetBlock).getByLabelText('New budget'), { target: { value: 'other' } });
    const size = within(budgetBlock).getByLabelText('Budget in whole GB') as HTMLInputElement;
    expect(size.value, 'it starts at what lets work in again').toBe('58');
    fireEvent.click(within(budgetBlock).getByRole('button', { name: 'Save' }));
    await within(budgetBlock).findByText(/Budget sent to the machine/);
    expect(calls.filter(c => c.method === 'PATCH').map(c => c.body)).toEqual([{ limitBytes: gb(58) }]);
  });

  it('says so when no budget the disk allows lets the work in, and offers none above what it allows', async () => {
    /* A 40 GB computer disk with a 15 GB reserve allows 25 GB; 30 GB used would need 36. */
    const disk = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(20), usedBytes: gb(30), reservedBytes: 0 },
      measures: { host: measure('host', gb(40), gb(30)), dockerVm: measure('dockerVm', gb(160), gb(108)) },
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(disk)], builtin: null }],
    });
    render(<Machines me={ME} />);
    const budgetBlock = region(await openResourcesCard(), 'Physical disk budget for this machine');
    expect(within(budgetBlock).getByText(/more than its budget of 20\sGB and more than a budget on this disk can be \(at most 25\sGB\)\. Free space\./)).toBeInTheDocument();
    fireEvent.change(within(budgetBlock).getByLabelText('New budget'), { target: { value: 'other' } });
    expect(within(budgetBlock).getByText(/from 10\sGB to 25\sGB/)).toBeInTheDocument();
    fireEvent.change(within(budgetBlock).getByLabelText('Budget in whole GB'), { target: { value: '26' } });
    expect(within(budgetBlock).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it('runs cleanup preview in alertdialog #29 (Cancel focused first, standard button order) and shows partial report without changing host or confirmed physical usage', async () => {
    const hostStop: DiskReasonView = {
      code: 'host_reserve',
      scope: 'host',
      effect: 'stop',
      actualBytes: gb(13),
      thresholdBytes: gb(15),
      resume: { freeAtLeastBytes: gb(16.5) },
    };
    let vmFree = gb(108);
    const plan: CleanupPlanView = {
      expectedBytes: gb(2),
      take: [
        { id: 'build-cache', kind: 'cache', bytes: gb(0.8) },
        { id: 'shared-layer', kind: 'shared', bytes: gb(1.2) },
      ],
      skips: [
        { id: 'saved-copy', reason: 'uncommitted', bytes: gb(0.6) },
        { id: 'restore-point', reason: 'restore_point', bytes: gb(0.8) },
      ],
    };
    const result: CleanupResultView = {
      state: 'partial',
      scope: 'dockerVm',
      expectedBytes: gb(2),
      actualBytes: gb(1.4),
      measurement: 'measured',
      released: [
        { id: 'build-cache', kind: 'cache', bytes: gb(0.2) },
        { id: 'shared-layer', kind: 'shared', bytes: gb(1.2) },
      ],
      skips: [
        { id: 'saved-copy', reason: 'uncommitted', bytes: gb(0.6) },
        { id: 'restore-point', reason: 'restore_point', bytes: gb(0.8) },
        { id: 'build-cache', kind: 'cache', reason: 'in_use', bytes: gb(0.6) },
      ],
    };

    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => [
        200,
        {
          machines: [
            machineWithDisk(
              baseDisk({
                measures: { host: measure('host', gb(500), gb(13)), dockerVm: measure('dockerVm', gb(160), vmFree) },
                admission: allWeights([hostStop]),
              }),
            ),
          ],
          builtin: null,
        },
      ],
      'POST /api/machines/m1/disk-cleanup/preview': [200, { plan }],
      'POST /api/machines/m1/disk-cleanup': () => {
        vmFree = gb(109.4);
        return [200, { result }];
      },
    });

    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const previewBtn = within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' });
    previewBtn.focus();
    fireEvent.click(previewBtn);

    const alertDialog = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    const buttons = within(alertDialog).getAllByRole('button');
    expect(buttons.map(b => b.textContent)).toEqual(['Run cleanup', 'Cancel']);
    expect(document.activeElement).toBe(buttons[1]);
    expect(alertDialog).toHaveTextContent(/2\s*GB/);
    expect(alertDialog).toHaveTextContent(/0\.8\s*GB/);
    expect(alertDialog).toHaveTextContent(/1\.2\s*GB/);

    fireEvent.click(buttons[0]!);
    const reportDialog = await screen.findByRole('dialog', { name: 'Cleanup report' });
    expect(reportDialog).toHaveTextContent(/1\.4\s*GB/);
    expect(reportDialog).toHaveTextContent(/0\.6\s*GB/);
    expect(reportDialog).toHaveTextContent(/13\s*GB/);
    expect(reportDialog).toHaveTextContent(/12\s*GB/);

    fireEvent.click(within(reportDialog).getByRole('button', { name: 'Close report' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Cleanup report' })).not.toBeInTheDocument());
    expect(document.activeElement).toBe(previewBtn);
    expect(factValue(region(card, 'Docker VM disk'), 'Available')).toBe('109.4\u00A0GB');
    expect(factValue(region(card, 'Host disk'), 'Available')).toBe('13\u00A0GB');
    expect(factValue(region(card, 'Hornhoof usage on this machine'), "Counted in this company's budget")).toBe('12\u00A0GB');
  });

  it('handles unavailable post-cleanup disk measure (after.state = unavailable), interrupted cleanup, and zero-byte cleanup without fabricating figures', async () => {
    let result: CleanupResultView = {
      state: 'interrupted',
      scope: 'dockerVm',
      expectedBytes: gb(2),
      actualBytes: gb(0.4),
      released: [{ id: 'cache', kind: 'cache', bytes: gb(0.4) }],
      skips: [{ id: 'work-copy', reason: 'active_job', bytes: gb(1.6) }],
      after: measure('dockerVm', null, null, { why: 'Docker VM disk reading timed out.' }),
    };
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(baseDisk())], builtin: null }],
      'POST /api/machines/m1/disk-cleanup/preview': [200, { plan: { expectedBytes: gb(2), take: [{ id: 'cache', kind: 'cache', bytes: gb(2) }], skips: [] } }],
      'POST /api/machines/m1/disk-cleanup': () => [200, { result }],
    });

    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    fireEvent.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    fireEvent.click(within(preview).getByRole('button', { name: 'Run cleanup' }));

    const report = await screen.findByRole('dialog', { name: 'Cleanup report' });
    expect(factValue(report, 'Actually freed inside Docker VM')).toBe('0.4\u00A0GB');
    expect(report).toHaveTextContent('The Docker VM disk reading after cleanup is unavailable right now.');
    expect(report).toHaveTextContent(/interrupted/i);
    fireEvent.click(within(report).getByRole('button', { name: 'Close report' }));

    result = { state: 'complete', scope: 'dockerVm', expectedBytes: 0, actualBytes: 0, released: [], skips: [], after: measure('dockerVm', gb(160), gb(108)) };
    fireEvent.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview2 = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    fireEvent.click(within(preview2).getByRole('button', { name: 'Run cleanup' }));
    const report2 = await screen.findByRole('dialog', { name: 'Cleanup report' });
    expect(factValue(report2, 'Actually freed inside Docker VM')).toBe('0\u00A0GB');
  });

  it('shows offline unavailable state, partial usage notice, VM threshold warning, and refreshes stale cleanup preview on 409', async () => {
    const offlineMachine = machineWithDisk(baseDisk(), { online: false, load: null });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [offlineMachine], builtin: null }],
    });
    const rOffline = render(<Machines me={ME} />);
    const offlineCard = await openResourcesCard();
    expect(within(offlineCard).getByText('Readings unavailable')).toBeInTheDocument();
    expect(within(offlineCard).getByText('Open Resources again when the machine is online.')).toBeInTheDocument();
    rOffline.unmount();

    const vmWarn: DiskReasonView = {
      code: 'vm_threshold',
      scope: 'dockerVm',
      effect: 'warn',
      actualBytes: gb(14),
      thresholdBytes: gb(12),
      resume: { freeAtLeastBytes: gb(15) },
    };
    const partialDisk = baseDisk({
      budget: { ...baseDisk().budget, partial: true },
      fileAreas: undefined,
      admission: allWeights([vmWarn]),
    });
    let staleOnce = true;
    let previewCalls = 0;
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [
        200,
        {
          machines: [
            machineWithDisk(partialDisk, {
              fileStore: { id: 'fs-1', limitBytes: null, areaBytes: gb(5), usedBytes: gb(1.5), diskFree: gb(100) },
            }),
          ],
          builtin: null,
        },
      ],
      'POST /api/machines/m1/disk-cleanup/preview': () => {
        previewCalls += 1;
        return [200, { plan: { at: `2026-12-06T16:30:0${previewCalls}.000Z`, expectedBytes: gb(previewCalls), eligible: [{ object: 'cache', expectedBytes: gb(previewCalls) }], skips: [] } }];
      },
      'POST /api/machines/m1/disk-cleanup': () => {
        if (staleOnce) {
          staleOnce = false;
          return [409, { error: { code: 'conflict', message: 'Preview is stale.' } }];
        }
        return [200, { result: { state: 'complete', expectedBytes: gb(2), actualBytes: gb(2), released: ['cache'], skips: [] } }];
      },
    });

    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    expect(within(card).getByText(/Partial report/)).toBeInTheDocument();
    expect(within(card).getByText(/Docker VM space is close to its threshold/)).toBeInTheDocument();
    expect(factValue(region(card, 'Company file areas'), ME.company.name)).toMatch(/1\.5\s*GB.*5\s*GB/);

    fireEvent.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    fireEvent.click(within(preview).getByRole('button', { name: 'Run cleanup' }));
    await waitFor(() => expect(within(preview).getByText(/Cleanup candidates changed/)).toBeInTheDocument());
    expect(preview).toHaveTextContent(/2\s*GB/);
    fireEvent.click(within(preview).getByRole('button', { name: 'Run cleanup' }));
    expect(await screen.findByRole('dialog', { name: 'Cleanup report' })).toBeInTheDocument();
  });

  it('traps Tab and Shift+Tab inside cleanup preview, closes on Escape and backdrop click, and labels company IDs without names', async () => {
    const disk = baseDisk({
      budget: {
        ...baseDisk().budget,
        byCompany: [
          { companyId: ME.company.id, kind: 'worktree', bytes: gb(3) },
          { companyId: 'c-other', kind: 'cache', bytes: gb(2) },
          { companyId: null, kind: 'log', bytes: gb(1) },
        ],
      },
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': [200, { machines: [machineWithDisk(disk)], builtin: null }],
      'POST /api/machines/m1/disk-cleanup/preview': [
        200,
        { plan: { expectedBytes: gb(1), take: [{ id: 'c1', kind: 'cache', bytes: gb(1) }], skips: [] } },
      ],
    });

    const user = userEvent.setup();
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const usage = region(card, 'Hornhoof usage on this machine');
    expect(usage).toHaveTextContent(ME.company.name);
    expect(usage).toHaveTextContent('Other company');
    expect(usage).toHaveTextContent('Not tied to a company');
    expect(usage).not.toHaveTextContent('This company');

    const previewBtn = within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' });
    previewBtn.focus();
    fireEvent.click(previewBtn);

    const dialog = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    const [runBtn, cancelBtn] = within(dialog).getAllByRole('button');
    expect(document.activeElement).toBe(cancelBtn);

    /* user.tab moves focus as a browser does unless the dialog takes the key, so each step proves the trap. */
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(runBtn);
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(cancelBtn);
    await user.tab();
    expect(document.activeElement).toBe(runBtn);
    await user.tab();
    expect(document.activeElement).toBe(cancelBtn);

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(document.activeElement).toBe(previewBtn);

    fireEvent.click(previewBtn);
    const reopened = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    fireEvent.pointerDown(reopened);
    expect(screen.getByRole('alertdialog', { name: 'Cleanup preview' })).toBeInTheDocument();
    fireEvent.pointerDown(reopened.parentElement!);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

describe('MachineDiskResources review repairs (#2375)', () => {
  const machines = (disk: MachineDiskView, over: Partial<MachineView> = {}) => [200, { machines: [machineWithDisk(disk, over)], builtin: null }] as [number, object];

  it('keeps the budget pause after a fresh host reading: the status stands on the worst of host reserve, VM threshold and budget', async () => {
    /* The Design case: 12 GB used of a 10 GB budget, the host refreshed with room, and an admission read before the budget changed. */
    let current = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(10), usedBytes: gb(12), reservedBytes: 0 },
      measures: { host: measure('host', gb(500), gb(13)), dockerVm: measure('dockerVm', gb(160), gb(108)) },
      admission: allWeights([{ code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: gb(13), thresholdBytes: gb(15), resume: { freeAtLeastBytes: gb(16.5) } }]),
    });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => machines(current),
      'POST /api/machines/m1/disk-measure': () => [202, { told: 1 }],
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    current = { ...current, measures: { ...current.measures, host: measure('host', gb(500), gb(26), { measuredAt: '2026-12-06T16:31:00.000Z' }) }, admission: allWeights([]) };
    fireEvent.click(within(region(card, 'Host disk')).getByRole('button', { name: 'Refresh host reading' }));
    const heading = await within(card).findByText(HEAVY_HEADING);
    expect(within(card).queryByText('Normal')).not.toBeInTheDocument();
    expect(heading.closest('[role="status"]')).toHaveTextContent(/12\s*GB used, 10\s*GB limit/);
  });

  it('shows the old disk-by-part block only for a node without the machine-wide report, and never a 0 GB Hornhoof total for it', async () => {
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': machines(baseDisk()) });
    const r1 = render(<Machines me={ME} />);
    const card = await openResourcesCard();
    expect(factValue(region(card, 'Hornhoof usage on this machine'), "Counted in this company's budget")).toBe('12\u00A0GB');
    expect(within(card).queryByText('Hornhoof in all')).not.toBeInTheDocument();
    expect(within(card).queryByText('Disk by part')).not.toBeInTheDocument();
    r1.unmount();

    const base = MACHINES[0]!;
    const oldReport = { total: gb(500), free: gb(230), threshold: gb(15), parts: { images: gb(3) }, low: null, cleaned: [] };
    const oldNode = { ...base, disk: null, load: { ...base.load!, disk: oldReport as unknown as NonNullable<MachineView['load']>['disk'] } };
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': [200, { machines: [oldNode], builtin: null }] });
    render(<Machines me={ME} />);
    const oldCard = await openResourcesCard();
    expect(within(oldCard).getByText('Hornhoof in all')).toBeInTheDocument();
  });

  it('marks a reading expired when only the admission says so, and says no fresh refresh over it', async () => {
    const expired: DiskReasonView = { code: 'measure_expired', scope: 'host', effect: 'warn', actualBytes: gb(40), thresholdBytes: gb(15), resume: { measured: true }, measuredAt: '2026-12-06T16:00:00.000Z' };
    const disk = baseDisk({
      measures: { host: measure('host', gb(500), gb(40), { measuredAt: '2026-12-06T16:00:00.000Z' }), dockerVm: measure('dockerVm', gb(160), gb(108)) },
      admission: allWeights([expired]),
    });
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': machines(disk) });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    expect(factValue(region(card, 'Host disk'), 'Available')).toMatch(/^40\s*GB Expired/);
    expect(factValue(region(card, 'Docker VM disk'), 'Available')).toBe('108\u00A0GB');
  });

  it('rounds free space down and the reserve and resume point up, so a stop never reads as room', async () => {
    const hostStop: DiskReasonView = { code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 14_960_000_000, thresholdBytes: 14_960_000_001, resume: { freeAtLeastBytes: 16_456_000_001 } };
    const disk = baseDisk({
      hostReserveBytes: 14_960_000_001,
      measures: { host: measure('host', gb(500), 14_960_000_000), dockerVm: measure('dockerVm', gb(160), gb(108)) },
      admission: allWeights([hostStop]),
    });
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': machines(disk) });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const status = within(card).getByText('New disk-writing operations paused').closest('[role="status"]') as HTMLElement;
    expect(status).toHaveTextContent(/14\.9\s*GB free, 15\s*GB required, resumes at 16\.5\s*GB free/);
    expect(factValue(region(card, 'Host disk'), 'Available')).toBe('14.9\u00A0GB');
    expect(factValue(region(card, 'Host disk'), 'Host reserve')).toMatch(/^15\s*GB/);
  });

  it('names checks and builds as what waits for the Docker VM threshold, while turns go on', async () => {
    const vmStop: DiskReasonView = { code: 'vm_threshold', scope: 'dockerVm', effect: 'stop', actualBytes: gb(8), thresholdBytes: gb(12), resume: { freeAtLeastBytes: gb(13.2) } };
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': machines(baseDisk({ admission: allWeights([vmStop]) })) });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    expect(within(card).getByText(CHECKS_HEADING)).toBeInTheDocument();
    expect(within(card).queryByText('New disk-writing operations paused')).not.toBeInTheDocument();
  });

  it('credits growth of another company without a name to another company, never to this one', async () => {
    const disk = baseDisk({ budget: { ...baseDisk().budget, growth: { companyId: 'c-other', kind: 'backups', deltaBytes: gb(1) } } });
    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': machines(disk) });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    expect(within(region(card, 'Hornhoof usage on this machine')).getByText(/Largest change/)).toHaveTextContent('Other company backups, +1');
  });

  it('says a budget or a host reading was only requested while the machine has not sent it (202), and confirms it once it has', async () => {
    let limit = gb(20);
    let hostAt = '2026-12-06T16:30:00.000Z';
    let hostFree = gb(230);
    const disk = () => baseDisk({ budget: { ...baseDisk().budget, limitBytes: limit }, measures: { host: measure('host', gb(500), hostFree, { measuredAt: hostAt }), dockerVm: measure('dockerVm', gb(160), gb(108)) } });
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': () => machines(disk()),
      'PATCH /api/machines/m1/disk-budget': () => [202, { told: 1 }],
      'POST /api/machines/m1/disk-measure': () => [202, { told: 1 }],
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    const budget = region(card, 'Physical disk budget for this machine');
    const host = region(card, 'Host disk');
    const select = within(budget).getByLabelText('New budget') as HTMLSelectElement;

    fireEvent.change(select, { target: { value: String(gb(10)) } });
    fireEvent.click(within(budget).getByRole('button', { name: 'Save' }));
    await within(budget).findByText(/Budget sent to the machine/);
    expect(within(budget).queryByText('Machine budget saved.')).not.toBeInTheDocument();
    expect(select.value).toBe(String(gb(10)));

    fireEvent.click(within(host).getByRole('button', { name: 'Refresh host reading' }));
    await within(host).findByText(/Reading requested from the machine/);
    expect(within(host).queryByText(/Host reading refreshed/)).not.toBeInTheDocument();

    /* The machine's next report carries both: the budget asked for and a new host reading. */
    limit = gb(10);
    hostAt = '2026-12-06T16:32:00.000Z';
    hostFree = gb(229);
    fireEvent.click(within(host).getByRole('button', { name: 'Refresh host reading' }));
    expect(await within(budget).findByText('Machine budget saved.')).toBeInTheDocument();
    expect(await within(host).findByText(/^Host reading refreshed\. Available: 229\sGB\.$/)).toBeInTheDocument();
    expect(within(host).queryByText(/Reading requested from the machine/)).not.toBeInTheDocument();
  });

  it('keeps focus inside both cleanup dialogs: from the report title, while a run is out, and back on Cancel after it fails', async () => {
    const user = userEvent.setup();
    const run = deferred<[number, object]>();
    let failRun = true;
    mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': machines(baseDisk()),
      'POST /api/machines/m1/disk-cleanup/preview': [200, { plan: { expectedBytes: gb(1), take: [{ id: 'c1', kind: 'cache', bytes: gb(1) }], skips: [] } }],
      'POST /api/machines/m1/disk-cleanup': () => (failRun ? run.promise : [200, { result: { state: 'complete', expectedBytes: gb(1), actualBytes: gb(1), released: [], skips: [] } }]),
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    await user.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    const runBtn = within(preview).getByRole('button', { name: 'Run cleanup' });
    await user.click(runBtn);
    await waitFor(() => expect(runBtn).toBeDisabled());
    expect(preview.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBeDisabled();
    await user.tab();
    expect(preview.contains(document.activeElement)).toBe(true);

    await act(async () => run.resolve([503, { error: { code: 'unavailable', message: 'Cleanup is busy.' } }]));
    await within(preview).findByRole('alert');
    expect(document.activeElement).toBe(within(preview).getByRole('button', { name: 'Cancel' }));

    failRun = false;
    await user.click(within(preview).getByRole('button', { name: 'Run cleanup' }));
    const report = await screen.findByRole('dialog', { name: 'Cleanup report' });
    expect(document.activeElement).toBe(within(report).getByRole('heading', { name: 'Cleanup report' }));
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(within(report).getByRole('button', { name: 'Close report' }));
    await user.tab();
    expect(document.activeElement).toBe(within(report).getByRole('button', { name: 'Close report' }));
  });

  it("names whose each employee's folder is, offers a checkbox only on one with unsaved work, off at first, and sends only the folders chosen (#2489)", async () => {
    const user = userEvent.setup();
    const plan: CleanupPlanView = {
      at: '2026-12-09T01:00:00.000Z',
      expectedBytes: gb(1),
      take: [{ id: 'n1/agents/a-1', area: 'agents', kind: 'temporaryCopy', bytes: gb(1), agent: { name: 'Lena', state: 'removed' } }],
      skips: [
        { id: 'n1/agents/a-2', reason: 'uncommitted', bytes: gb(2), path: 'shop', agent: { name: 'Mo', state: 'moved' } },
        { id: 'n1/agents/a-3', reason: 'in_use', bytes: gb(1), agent: { name: 'Rita', state: 'moved' } },
        { id: 'n1/tests/part-1', reason: 'uncommitted', bytes: gb(1) },
      ],
    };
    const calls = mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': machines(baseDisk()),
      'POST /api/machines/m1/disk-cleanup/preview': [200, { plan }],
      'POST /api/machines/m1/disk-cleanup': [200, { result: { state: 'complete', expectedBytes: gb(3), actualBytes: gb(3), released: [], skips: [] } }],
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    await user.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    expect(within(preview).getByText('Working folder of Lena, removed employee')).toBeTruthy();
    expect(within(preview).getByText('Working folder of Mo, moved to another plan')).toBeTruthy();
    expect(within(preview).getByText('Unsaved work in shop.')).toBeTruthy();
    const estimate = () => factValue(preview, 'Estimated space to free inside Docker VM');
    const before = estimate();

    const boxes = within(preview).getAllByRole('checkbox', { name: 'Remove anyway, with its unsaved work' });
    expect(boxes, 'only the folder of an employee with unsaved work').toHaveLength(1);
    const box = boxes[0]!;
    expect(box).not.toBeChecked();
    expect(box).toHaveAccessibleDescription('Working folder of Mo, moved to another plan');
    expect(within(preview).queryByText('The folders you chose are removed with their unsaved work. It cannot be restored.')).toBeNull();

    await user.click(box);
    expect(box).toBeChecked();
    expect(estimate(), 'the chosen folder counts in the estimate').not.toBe(before);
    expect(within(preview).getByText('The folders you chose are removed with their unsaved work. It cannot be restored.')).toBeTruthy();
    await user.click(box);
    expect(box).not.toBeChecked();
    expect(estimate()).toBe(before);
    await user.click(box);

    await user.click(within(preview).getByRole('button', { name: 'Run cleanup' }));
    await screen.findByRole('dialog', { name: 'Cleanup report' });
    const sent = calls.filter(call => call.method === 'POST' && call.path === '/api/machines/m1/disk-cleanup');
    expect(sent.map(call => call.body)).toEqual([{ previewAt: plan.at, unsaved: ['n1/agents/a-2'] }]);
  });

  it('sends no unsaved folder when the owner chose none', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /api/subscriptions': [200, { subscriptions: SUBS }],
      'GET /api/machines': machines(baseDisk()),
      'POST /api/machines/m1/disk-cleanup/preview': [200, { plan: { at: '2026-12-09T01:00:00.000Z', expectedBytes: 0, take: [], skips: [{ id: 'n1/agents/a-2', reason: 'unpushed', bytes: gb(2), path: '.', agent: { name: null, state: 'unknown' } }] } }],
      'POST /api/machines/m1/disk-cleanup': [200, { result: { state: 'complete', expectedBytes: 0, actualBytes: 0, released: [], skips: [] } }],
    });
    render(<Machines me={ME} />);
    const card = await openResourcesCard();
    await user.click(within(region(card, 'Cleanup')).getByRole('button', { name: 'Preview cleanup' }));
    const preview = await screen.findByRole('alertdialog', { name: 'Cleanup preview' });
    expect(within(preview).getByText('Working folder a-2, no employee of this company')).toBeTruthy();
    expect(within(preview).getByText('Unsaved work in the folder itself.')).toBeTruthy();
    await user.click(within(preview).getByRole('button', { name: 'Run cleanup' }));
    await screen.findByRole('dialog', { name: 'Cleanup report' });
    expect(calls.filter(call => call.method === 'POST' && call.path === '/api/machines/m1/disk-cleanup').map(call => call.body)).toEqual([{ previewAt: '2026-12-09T01:00:00.000Z' }]);
  });

  /* The server's rule since #2374 (contract v1.3): the budget and the reserve are the computer's, shared by every company on it,
     so only the one who joined it sets them, and no one on the server's own computer; a fresh reading is the machine owner's
     or the CEO's. A cleanup reaches every installation on the computer, so it follows the budget. Someone else who sees the
     whole company gets none of them. */
  it("offers disk actions without server flags by the server rule: the budget and a cleanup to the one who joined the computer, never on the server's own, a reading to them or the CEO", async () => {
    const noFlags = baseDisk({ permissions: undefined });
    const joiner = { id: 'p9', name: 'Other owner' };
    const ceo: Me = { ...ME, person: { ...ME.person, id: 'p2', isOwner: true, scopeKind: 'company' } };
    const deputy: Me = { ...ME, person: { ...ME.person, id: 'p3', isOwner: false, scopeKind: 'company' }, canDecideCompany: false };
    const joined: Me = { ...ME, person: { ...ME.person, id: joiner.id, isOwner: false, scopeKind: 'listed' }, canDecideCompany: false };
    const serverHere: BuiltinView = { online: true, load: null, running: { agents: [], parts: [] }, machine: { id: MACHINES[0]!.id, hostname: MACHINES[0]!.hostname } as BuiltinView['machine'] };
    const offered = async (me: Me, builtin: BuiltinView | null = null, disk = noFlags) => {
      mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': [200, { machines: [machineWithDisk(disk, { owner: joiner })], builtin }] });
      const shown = render(<Machines me={me} />);
      const card = await openResourcesCard();
      const has = (name: string) => within(card).queryByRole('button', { name }) !== null;
      const seen = { budget: has('Save'), measure: has('Refresh host reading'), clean: has('Preview cleanup') };
      shown.unmount();
      return seen;
    };

    expect(await offered(joined), 'the one who joined the computer').toEqual({ budget: true, measure: true, clean: true });
    expect(await offered(ceo), 'the CEO of a computer someone else joined').toEqual({ budget: false, measure: true, clean: false });
    expect(await offered(deputy), 'another who sees the whole company').toEqual({ budget: false, measure: false, clean: false });
    expect(await offered(joined, serverHere), "the server's own computer").toEqual({ budget: false, measure: true, clean: false });
    expect(await offered(joined, serverHere, baseDisk()), "the server's own computer, whatever flags it has").toEqual({ budget: false, measure: true, clean: false });
  });

  it('never calls the disk normal while the server holds work back, even with no reason given, and shows a reason it does not know yet', async () => {
    const show = async (disk: MachineDiskView) => {
      mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': [200, { machines: [machineWithDisk(disk)], builtin: null }] });
      const shown = render(<Machines me={ME} />);
      const card = await openResourcesCard();
      const status = within(card).getByText(HEAVY_HEADING).closest('[role="status"]') as HTMLElement;
      const text = status.textContent ?? '';
      shown.unmount();
      return text;
    };
    const allowed = { status: 'allowed' as const, reasons: [] };
    const silent = await show(baseDisk({ admission: { turn: allowed, light: allowed, heavy: { status: 'stopped', reasons: [] } } }));
    expect(silent).not.toContain('New operations can use disk space.');

    const newer = { code: 'inode_reserve', scope: 'host', effect: 'stop', actualBytes: 1, thresholdBytes: 2, resume: { measured: true } } as unknown as DiskReasonView;
    const told = await show(baseDisk({ admission: { turn: allowed, light: allowed, heavy: { status: 'stopped', reasons: [newer] } } }));
    expect(told).toContain('inode_reserve');

    /* An unknown reason code matching an Object.prototype key is formatted via otherReason, an unknown effect counts as a stop even while admission statuses are allowed, and a warning status with no reason never shows normal. */
    const protoAndUnknownEffect = { code: 'toString', scope: 'host', effect: 'pause', actualBytes: 1, thresholdBytes: 2, resume: { measured: true } } as unknown as DiskReasonView;
    const unknownEffectText = await show(baseDisk({ admission: { turn: allowed, light: allowed, heavy: { status: 'allowed', reasons: [protoAndUnknownEffect] } } }));
    expect(unknownEffectText).toContain('toString');
    expect(unknownEffectText).not.toContain('[object');

    mockApi({ 'GET /api/subscriptions': [200, { subscriptions: SUBS }], 'GET /api/machines': [200, { machines: [machineWithDisk(baseDisk({ admission: { turn: allowed, light: allowed, heavy: { status: 'warning', reasons: [] } } }))], builtin: null }] });
    const warnShown = render(<Machines me={ME} />);
    const warnCard = await openResourcesCard();
    const warnStatus = within(warnCard).getByText('Warning').closest('[role="status"]') as HTMLElement;
    expect(warnStatus).toHaveClass('warning');
    expect(warnStatus.textContent ?? '').not.toContain('New operations can use disk space.');
    warnShown.unmount();
  });

  it('flags diskAdmissionTrouble only for online machines whose admission is held or whose budget is past its limit', () => {
    const allowed = { status: 'allowed' as const, reasons: [] };
    const stoppedDisk = baseDisk({ admission: { turn: allowed, light: allowed, heavy: { status: 'stopped', reasons: [] } } });
    const [offlineRow] = machineRows([machineWithDisk(stoppedDisk, { online: false })], null, SUBS, 'Server');
    expect(diskAdmissionTrouble(offlineRow!)).toBe(false);

    const overBudgetOnly = baseDisk({
      budget: { ...baseDisk().budget, limitBytes: gb(10), usedBytes: gb(9), reservedBytes: gb(2) },
      admission: { turn: allowed, light: allowed, heavy: allowed },
    });
    const [budgetRow] = machineRows([machineWithDisk(overBudgetOnly, { online: true })], null, SUBS, 'Server');
    expect(diskAdmissionTrouble(budgetRow!)).toBe(true);
  });
});
