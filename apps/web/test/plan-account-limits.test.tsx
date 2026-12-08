import { UNKNOWN_WINDOW, type Limits } from '@hornhoof/protocol';
import { render, screen, within } from '@testing-library/react';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import { AgentWindow } from '../src/screens/AgentWindow';
import type { OrchestratorState, PlanQuota, SubView } from '../src/types';
import { AccountQuotas, LimitCell, LimitSummary, PlanHeadLimits } from '../src/ui/PlanLimits';
import { holdingWords, probeOf, windowName } from '../src/ui/subscription';
import { CARD, ME, mockApi, ORG, SUBS } from './api-mock';

/* xterm needs a real canvas; the window only has to know the terminal is there. */
vi.mock('../src/ui/AgentTerminal', () => ({ AgentTerminal: () => <div data-testid="live-terminal" /> }));

/* #2149: a Codex plan's quota counts by account. The card shows each account's last reading with its time, and a refusal
   whose provider said no time it ends waits for a check of Hornhoof's, which it calls so and never a reset. Made-up machines,
   numbers and times. */
const NOW = Date.parse('2099-11-19T20:00:00.000Z');
const at = (minutes: number) => new Date(NOW + minutes * 60_000).toISOString();
const machine = (id: string, online: boolean) => ({ id, hostname: `${id}-box`, status: 'ready' as const, online });
const fiveHours = (utilization: number, resetsAt: string | null = at(180)) => ({ name: 'five_hour', utilization, resetsAt });
/* A refusal that named no window and no time: its window is unknown, and Hornhoof checks the plan again in 12 minutes. */
const PROBED: Limits = { status: 'rejected', windows: [fiveHours(0.5), { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: null }], probeAt: at(12) };
const quota = (machineIds: string[], limits: Limits | null, minutesAgo: number | null, confirmed = true): PlanQuota =>
  ({ machineIds, confirmed, limits, limitsUpdatedAt: minutesAgo === null ? null : at(-minutesAgo) });
const plan = (over: Partial<SubView> = {}): SubView => ({
  ...SUBS[0]!, id: 's-codex', provider: 'codex', label: 'Codex', agents: [],
  machines: [machine('alpha', true), machine('beta', true), machine('gamma', false), machine('delta', true), machine('omega', true)],
  limits: PROBED, limitsUpdatedAt: at(-1), ...over,
});
const lineOf = (card: HTMLElement, host: string) => within(card).getByText(host, { selector: 'dt bdi' }).closest('dt')!.nextElementSibling as HTMLElement;

describe('the quota of each account of a Codex plan (#2149)', () => {
  it('shows each account with its machines: fresh, at its limit until a check, offline with its last reading, stale past its reset, and unknown', () => {
    const sub = plan({
      quotas: [
        quota(['alpha', 'beta'], PROBED, 1),
        quota(['gamma'], { status: 'allowed', windows: [fiveHours(0.2)] }, 5, false),
        quota(['delta'], { status: 'rejected', windows: [fiveHours(1, at(-10))] }, 180),
        quota(['omega'], null, null),
      ],
    });
    const { container } = render(<AccountQuotas sub={sub} now={NOW} />);
    const card = container as HTMLElement;
    expect(within(card).getByRole('heading', { name: 'Quota by account' })).toBeInTheDocument();
    /* One account on two machines, at its limit: no reset is known, so it says when Hornhoof checks again. */
    const shared = lineOf(card, 'alpha-box, beta-box');
    expect(shared.textContent).toMatch(/^5 hours 50%limit reached, next check in 12\s+min$/);
    expect(shared.textContent).not.toMatch(/resets/);
    /* An account its provider did not confirm, whose machine is offline: its last reading and how old it is. */
    const away = lineOf(card, 'gamma-box');
    expect(away.textContent).toMatch(/^5 hours 20%Offline, last reading 5\s+min ago/);
    expect(away.textContent).toContain(en.subs.quotas.unconfirmed);
    expect(shared.textContent).not.toContain(en.subs.quotas.unconfirmed);
    /* A reset that passed with no reading since confirms nothing: the last share with its age, and no limit. */
    const stale = lineOf(card, 'delta-box');
    expect(stale.textContent).toMatch(/^5 hours 100%3\s+h ago$/);
    /* No reading yet: unknown, never an empty quota. */
    expect(lineOf(card, 'omega-box').textContent).toBe('Unknown, no reading yet');
  });

  it('shows nothing for a plan whose quota is one, or from an older server', () => {
    expect(render(<AccountQuotas sub={plan({ quotas: [] })} now={NOW} />).container.textContent).toBe('');
    expect(render(<AccountQuotas sub={plan({ quotas: undefined })} now={NOW} />).container.textContent).toBe('');
  });

  it('names a window of unknown length so, never five hours, and calls the time a check in the head, the list and a machine', () => {
    expect(windowName(en, UNKNOWN_WINDOW)).toBe('Window unknown');
    expect(windowName(ru, UNKNOWN_WINDOW)).toBe('Окно неизвестно');
    const sub = plan();
    const head = render(<PlanHeadLimits sub={sub} now={NOW} />).container;
    const windows = [...head.querySelectorAll<HTMLElement>('.pl-limit')];
    expect(windows.map(w => w.querySelector('dt')!.textContent)).toEqual(['5\u00a0hours', 'Window unknown']);
    expect(windows[1]!.querySelector('.pl-reset')!.textContent).toMatch(/^Limit reached, next check in 12\s+min$/);
    expect(head.querySelector('[role="group"]')!.getAttribute('aria-label')).toMatch(/^Limit reached, next check in 12\s+min$/);
    expect(render(<LimitCell sub={sub} name="seven_day" now={NOW} />).container.textContent).toMatch(/limit reached, next check in 12\s+min/);
    expect(render(<LimitSummary sub={sub} now={NOW} ready />).container.textContent).toMatch(/limit reached, next check in 12\s+min/);
  });

  it('keeps the provider reset where one is known, and says the limit alone once the check is past', () => {
    const reset: Limits = { status: 'rejected', windows: [{ name: UNKNOWN_WINDOW, utilization: 1, resetsAt: at(90) }] };
    const head = render(<PlanHeadLimits sub={plan({ limits: reset })} now={NOW} />).container;
    expect(head.querySelector('.pl-reset')!.textContent).toMatch(/^Limit reached, resets in 1\s+h 30\s+min$/);
    const state = { group: null, reached: true, resetsAt: null };
    expect(probeOf(PROBED, state)).toBe(at(12));
    expect(probeOf(PROBED, { ...state, resetsAt: at(90) })).toBeNull();
    expect(probeOf(PROBED, { ...state, reached: false })).toBeNull();
    expect(probeOf({ ...PROBED, groups: [] }, { ...state, group: { name: 'Codex', status: 'rejected', windows: [], probeAt: at(3) } })).toBe(at(3));
    expect(holdingWords(en, 'en', { ...state, probeAt: at(-1) }, NOW)).toEqual({ words: 'limit reached' });
    expect(holdingWords(ru, 'ru', { ...state, probeAt: at(12) }, NOW).words).toMatch(/^лимит исчерпан, следующая проверка через 12\s+мин$/);
  });

  it('gives quota, the share for tasks and the turns per machine labels of their own in every language', () => {
    for (const t of [en, ru]) {
      const labels = [t.subs.limits, t.subs.quotas.title, t.subs.share, t.subs.turnLimit];
      expect(new Set(labels).size).toBe(labels.length);
      expect(t.subs.probeIn('1')).not.toBe(t.subs.resetsIn('1'));
      expect(t.subs.limitProbe('1')).not.toBe(t.subs.limitReached('1'));
    }
  });
});

describe("the wait at a plan's limit in an employee's window (#2149)", () => {
  const EVENTS = '/api/agents/orchestrator/events';
  const READY = { ready: true, reason: null, busy: false, runningJobId: null, queued: 1 };
  function openWindow(state: Partial<OrchestratorState>, language: 'en' | 'ru' = 'en') {
    localStorage.setItem('hh-lang', language);
    onTestFinished(() => localStorage.removeItem('hh-lang'));
    mockApi({
      'GET /api/agents/orchestrator': [200, { ...CARD, id: ORG.orchestrator!.id, kind: 'orchestrator', name: 'Orchestrator' }],
      [`GET ${EVENTS}?last=300`]: [200, { events: [], state: { ...READY, ...state } }],
      'POST /api/agents/orchestrator/start': [200, { started: false }],
    });
    render(<LanguageProvider><AgentWindow me={ME} org={ORG} agentId="orchestrator" onClose={() => {}} /></LanguageProvider>);
  }

  it('says until when the turns wait where the provider said when its limit starts over', async () => {
    openWindow({ limitUntil: at(90) });
    expect(await screen.findByText(/^The plan is at its limit\. Turns wait until .+ and go on by themselves then\.$/)).toBeInTheDocument();
    expect(screen.queryByText(/Next check at/)).toBeNull();
  });

  it('says when Hornhoof checks the plan again where the provider said no time, never as a reset', async () => {
    openWindow({ limitUntil: at(12), limitProbe: true });
    expect(await screen.findByText(/^The plan is at its limit, and its provider said no time it starts over\. Next check at .+; turns go on by themselves once the plan takes them\.$/)).toBeInTheDocument();
    expect(screen.queryByText(/Turns wait until/)).toBeNull();
  });

  it('says the check in Russian', async () => {
    openWindow({ limitUntil: at(12), limitProbe: true }, 'ru');
    expect(await screen.findByText(/^Лимит подписки исчерпан, а провайдер не сказал, когда он сбросится\. Следующая проверка в .+/)).toBeInTheDocument();
  });
});

