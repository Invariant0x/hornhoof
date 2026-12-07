import { limitState } from '@hornhoof/protocol';
import { render, screen, within } from '@testing-library/react';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { en } from '../src/i18n/en';
import { Subscriptions } from '../src/screens/Subscriptions';
import type { Limits, RunningAgent, SubView } from '../src/types';
import { LimitCell, LimitMeters, LimitSummary, PlanHeadLimits } from '../src/ui/PlanLimits';
import { resetDuration } from '../src/ui/reset';
import { clock, stateOf, windowUsage } from '../src/ui/subscription';
import { keepUnits } from '../src/ui/units';
import { ME, RUNNING_AGENTS, SUBS } from './api-mock';
import { lists, openAll, openCards, rowOf, waitFor } from './subscriptions-helpers';

/* A plan whose provider keeps its limits by model group, as Antigravity's /usage tells them (#1589): its Claude and GPT
   models used their week while its Gemini models have most of theirs. Made-up numbers. */
const GEMINI = {
  name: 'Gemini Models',
  about: 'Models within this group: Gemini Flash, Gemini Pro',
  status: 'allowed' as const,
  windows: [{ name: 'five_hour', utilization: 0.1, resetsAt: '2099-11-19T22:00:00.000Z' }, { name: 'seven_day', utilization: 0.06, resetsAt: '2099-11-24T10:00:00.000Z' }],
  complete: true,
};
const OTHERS = {
  name: 'Claude and GPT models',
  about: 'Models within this group: Claude Opus, Claude Sonnet, GPT-OSS',
  status: 'rejected' as const,
  windows: [{ name: 'five_hour', utilization: 1, resetsAt: '2099-11-19T23:00:00.000Z' }, { name: 'seven_day', utilization: 1, resetsAt: '2099-11-22T08:00:00.000Z' }],
  complete: true,
};
const GROUPED: Limits = { status: 'rejected', windows: OTHERS.windows, complete: true, groups: [GEMINI, OTHERS] };
const AGY: SubView = { ...SUBS[0]!, id: 's-agy', provider: 'antigravity', label: 'Antigravity', agents: [], limits: GROUPED };
const serve = (sub: SubView) => lists({ 'GET /api/subscriptions': [200, { subscriptions: [sub] }] });
const agentOn = (id: string, model: string): RunningAgent => ({ ...RUNNING_AGENTS[0]!, id, name: id, model });
/* The windows of a group in the head of a card (#2223), each named by its group and itself. */
const headWindows = (card: HTMLElement, group: string) => [...card.querySelectorAll<HTMLElement>('.pl-limit')].filter(window_ => window_.querySelector('dt')!.textContent!.startsWith(`${group}: `));

describe('a plan that keeps its limits by model group', () => {
  it('shows each window of each group in the head of its card, with its usage, reset, bar and warning at 100%', async () => {
    const zeroAndFull: SubView = {
      ...AGY,
      limits: {
        ...GROUPED,
        groups: [
          { ...GEMINI, windows: [{ name: 'five_hour', utilization: 0, resetsAt: '2099-11-19T22:00:00.000Z' }, { name: 'seven_day', utilization: 0.1, resetsAt: '2099-11-24T10:00:00.000Z' }] },
          OTHERS,
        ],
      },
    };
    serve(zeroAndFull);
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = rowOf('Antigravity');
    expect(within(card).queryByRole('heading', { name: 'Limits' })).toBeNull();
    for (const [group, shares, full] of [['Gemini Models', ['0%', '10%'], 0], ['Claude and GPT models', ['100%', '100%'], 2]] as const) {
      const windows = headWindows(card, group);
      expect(windows.map(w => w.querySelector('dt')!.textContent)).toEqual([`${group}: 5\u00a0hours`, `${group}: 7\u00a0days`]);
      expect(windows.map(w => w.querySelector('.pl-value')!.textContent)).toEqual(shares);
      for (const w of windows) expect(w.querySelector('.pl-reset')!.textContent).toMatch(full ? /^Limit reached, resets in / : /^resets in /);
      expect(windows.filter(w => w.querySelector('.bar'))).toHaveLength(2);
      expect(windows.filter(w => w.classList.contains('full') && w.querySelector('.bar.max'))).toHaveLength(full);
      expect(windows.map(w => w.querySelector('.bar > i')!.getAttribute('style'))).toEqual(shares.map(share => `width: ${share};`));
    }
  });

  it('with no employee on it, has room while one group has room, and is at its limit only while every group is, shown by the first to start over, staying online', () => {
    const now = Date.parse('2099-11-19T20:00:00.000Z');
    expect(limitState(AGY, now)).toEqual({ group: GEMINI, reached: false, resetsAt: null });
    const geminiOut = { ...GEMINI, status: 'rejected' as const, windows: [{ name: 'seven_day', utilization: 1, resetsAt: '2099-11-23T00:00:00.000Z' }] };
    const allOut: SubView = { ...AGY, limits: { ...GROUPED, groups: [geminiOut, OTHERS] } };
    expect(limitState(allOut, now)).toEqual({ group: OTHERS, reached: true, resetsAt: '2099-11-22T08:00:00.000Z' });
    /* A limit is no state of the plan: it stays online, and its limits and card say it waits. */
    expect(stateOf(allOut)).toBe('ready');
    /* A plan with one limit for all reads as before. */
    expect(limitState({ limits: { status: 'rejected', windows: OTHERS.windows } }, now)).toEqual({ group: null, reached: true, resetsAt: '2099-11-22T08:00:00.000Z' });
  });

  it('speaks for the group its employees run on: the one at its limit that they use, else the one most of them use', () => {
    const now = Date.parse('2099-11-19T20:00:00.000Z');
    const on = (...models: string[]): SubView => ({ ...AGY, agents: models.map((model, i) => agentOn(`a${i}`, model)) });
    expect(limitState(on('gemini-4-argon', 'gemini-4-argon', 'claude-sonnet-5-5'), now)).toEqual({ group: OTHERS, reached: true, resetsAt: '2099-11-22T08:00:00.000Z' });
    /* A group at its limit that nobody runs on holds nobody. */
    expect(limitState(on('gemini-4-argon'), now)).toEqual({ group: GEMINI, reached: false, resetsAt: null });
    const room = { ...OTHERS, status: 'allowed' as const, windows: [{ name: 'seven_day', utilization: 0.5, resetsAt: '2099-11-22T08:00:00.000Z' }] };
    expect(limitState({ ...on('gemini-4-argon', 'claude-opus-5-5', 'gpt-oss-120b'), limits: { ...GROUPED, groups: [GEMINI, room] } }, now)).toEqual({ group: room, reached: false, resetsAt: null });
    /* A reading too old to say anything current stops nobody, and still shows the group they run on. */
    expect(limitState({ ...on('claude-sonnet-5-5'), limitsUpdatedAt: '2099-11-19T19:00:00.000Z' }, now)).toEqual({ group: OTHERS, reached: false, resetsAt: null });
  });

  it("shows one row and one bar for the provider's own model group in the list cell, even when another group is fuller", async () => {
    serve(AGY);
    render(<Subscriptions me={ME} />);
    const row = await waitFor(() => rowOf('Antigravity'));
    expect(within(row).getByText('Online')).toBeInTheDocument();
    const five = [...row.querySelectorAll('td')].find(td => td.textContent?.includes('Gemini Models: 10%'));
    expect(five?.textContent).toMatch(/^Gemini Models: 10%, resets in /);
    expect(five?.textContent).not.toContain('Claude and GPT models');
    expect(five?.querySelectorAll('li')).toHaveLength(0);
    expect(five?.querySelectorAll('.bar')).toHaveLength(1);
    expect(five?.querySelector<HTMLElement>('.bar i')?.style.width).toBe('10%');
    expect(five?.querySelector('.bar.max')).toBeNull();
    const week = [...row.querySelectorAll('td')].find(td => td.textContent?.includes('Gemini Models: 6%'));
    expect(week?.textContent).toMatch(/^Gemini Models: 6%, resets in /);
    expect(week?.textContent).not.toContain('Claude and GPT models');
    expect(week?.querySelectorAll('.bar')).toHaveLength(1);
    expect(week?.querySelector<HTMLElement>('.bar i')?.style.width).toBe('6%');
  });

  it('shows the group its employees run on in the list cell, whatever the order of the groups', () => {
    const plan: SubView = {
      ...AGY,
      agents: [agentOn('a1', 'claude-sonnet-5-5'), agentOn('a2', 'gpt-oss-120b')],
      limits: { ...GROUPED, groups: [OTHERS, GEMINI] },
      limitsUpdatedAt: '2099-11-19T20:00:00.000Z',
    };
    const { container } = render(<LimitCell sub={plan} name="five_hour" now={Date.parse('2099-11-19T20:01:00.000Z')} />);
    expect(container.textContent).toMatch(/^Claude and GPT models: 100%, limit reached, resets in /);
    expect(container.textContent).not.toContain('Gemini Models');
    expect(container.querySelectorAll('.bar')).toHaveLength(1);
    expect(container.querySelector<HTMLElement>('.bar i')?.style.width).toBe('100%');
  });

  it('shows the group at its limit that employees use, else the one most use, else with nobody on a known group the first', () => {
    const alpha = { name: 'Tier Alpha', about: 'Models: alpha-1', status: 'allowed' as const, windows: [{ name: 'five_hour', utilization: 0.9, resetsAt: '2099-11-19T23:00:00.000Z' }], complete: true };
    const beta = { name: 'Tier Beta', about: 'Models: beta-fast, beta-pro', status: 'allowed' as const, windows: [{ name: 'five_hour', utilization: 0.2, resetsAt: '2099-11-19T22:00:00.000Z' }], complete: true };
    const now = Date.parse('2099-11-19T20:01:00.000Z');
    const base: SubView = { ...AGY, limits: { status: 'allowed', windows: alpha.windows, complete: true, groups: [alpha, beta] }, limitsUpdatedAt: '2099-11-19T20:00:00.000Z' };
    const staff = [agentOn('a1', 'alpha-1'), agentOn('a2', 'beta-pro'), agentOn('a3', 'beta-fast'), agentOn('a4', '')];

    const { container, rerender } = render(<LimitCell sub={{ ...base, agents: staff }} name="five_hour" now={now} />);
    expect(container.textContent).toMatch(/^Tier Beta: 20%, resets in /);
    expect(container.textContent).not.toContain('Tier Alpha');
    expect(container.querySelector<HTMLElement>('.bar i')?.style.width).toBe('20%');

    const spent = { ...alpha, status: 'rejected' as const, windows: [{ ...alpha.windows[0]!, utilization: 1 }] };
    rerender(<LimitCell sub={{ ...base, agents: staff, limits: { status: 'rejected', windows: spent.windows, complete: true, groups: [spent, beta] } }} name="five_hour" now={now} />);
    expect(container.textContent).toMatch(/^Tier Alpha: 100%, limit reached, resets in /);

    /* Equal employee counts or no employees on the plan keep the first group reported by the provider. */
    rerender(<LimitCell sub={{ ...base, agents: [agentOn('a1', 'alpha-1'), agentOn('a2', 'beta-pro')] }} name="five_hour" now={now} />);
    expect(container.textContent).toMatch(/^Tier Alpha: 90%, resets in /);

    rerender(<LimitCell sub={{ ...base, agents: undefined }} name="five_hour" now={now} />);
    expect(container.textContent).toMatch(/^Tier Alpha: 90%, resets in /);
  });

  it('stays on the main group when its window reset passes, without switching to another group', () => {
    const gemini = { ...GEMINI, windows: [{ name: 'seven_day', utilization: 0.1, resetsAt: '2099-11-22T08:00:00.000Z' }] };
    const others = { ...OTHERS, windows: [{ name: 'seven_day', utilization: 1, resetsAt: '2099-11-22T09:00:00.000Z' }] };
    const plan: SubView = { ...AGY, limits: { ...GROUPED, groups: [gemini, others] }, limitsUpdatedAt: '2099-11-22T07:55:00.000Z' };
    const { container, rerender } = render(<LimitCell sub={plan} name="seven_day" now={Date.parse('2099-11-22T07:59:00.000Z')} />);
    expect(container.textContent).toMatch(/^Gemini Models: 10%, /);
    expect(container.querySelectorAll('.bar')).toHaveLength(1);
    rerender(<LimitCell sub={plan} name="seven_day" now={Date.parse('2099-11-22T08:01:00.000Z')} />);
    expect(container.textContent).toBe('Gemini Models: 10%, 6\u00a0min ago');
    expect(container.textContent).not.toContain('Claude and GPT models');
    expect(container.querySelectorAll('.bar')).toHaveLength(1);
  });

  it('says on the card and in the list which window a group does not have, and which one is not known yet', async () => {
    /* Gemini names every window it has and has no five hours; Claude and GPT told only their week. */
    const weekOnly = { ...GEMINI, windows: [GEMINI.windows[1]!] };
    const untold = { ...OTHERS, complete: false, windows: [OTHERS.windows[1]!] };
    serve({ ...AGY, limits: { ...GROUPED, groups: [weekOnly, untold] } });
    render(<Subscriptions me={ME} />);
    const row = await waitFor(() => rowOf('Antigravity'));
    const five = [...row.querySelectorAll('td')].find(td => td.textContent?.includes('Gemini Models: Not on this plan'));
    expect(five?.textContent).toBe('Gemini Models: Not on this plan');
    expect(five?.querySelector('.cell-na')).toBeInTheDocument();
    expect(five?.querySelectorAll('.bar')).toHaveLength(0);
    openCards();
    const card = rowOf('Antigravity');
    const fiveHours = (group: string) => headWindows(card, group)[0]!.querySelector('.pl-value')!.textContent;
    expect(fiveHours('Gemini Models')).toBe('Not on this plan');
    /* The five hours nobody told of are not shown at all (#2339). */
    expect(headWindows(card, 'Claude and GPT models').map(w => w.querySelector('dt')!.textContent)).toEqual(['Claude and GPT models: 7\u00a0days']);
  });

  it('sorts grouped plans by the usage of the group the list cell shows', () => {
    const now = Date.parse('2099-11-19T20:00:00.000Z');
    const fresh = { ...AGY, limitsUpdatedAt: '2099-11-19T19:59:00.000Z' };
    expect(windowUsage(fresh, 'five_hour', now)).toBe(0.1);
    expect(windowUsage(fresh, 'seven_day', now)).toBe(0.06);
    expect(windowUsage({ ...fresh, agents: [agentOn('a1', 'claude-sonnet-5-5')] }, 'five_hour', now)).toBe(1);
    expect(windowUsage({ ...SUBS[0]!, kind: 'api_key' }, 'five_hour', now)).toBeNull();
    expect(windowUsage({ ...SUBS[0]!, limits: { status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.42, resetsAt: '2099-11-19T22:00:00.000Z' }] }, limitsUpdatedAt: '2099-11-19T19:59:00.000Z' }, 'five_hour', now)).toBe(0.42);
  });

  it("shows an employee the group of its own model with bars, and every group for a model of none known", () => {
    const { unmount } = render(<LimitMeters sub={AGY} now={Date.now()} model="gemini-4-argon" />);
    expect(screen.getByText('Limits: Gemini Models')).toBeInTheDocument();
    expect(screen.queryByText('Limits: Claude and GPT models')).toBeNull();
    expect(document.querySelectorAll('.bar')).toHaveLength(2);
    unmount();
    const second = render(<LimitMeters sub={AGY} now={Date.now()} model="claude-sonnet-5-5" />);
    expect(screen.getByText('Limits: Claude and GPT models')).toBeInTheDocument();
    expect(screen.queryByText('Limits: Gemini Models')).toBeNull();
    expect(document.querySelectorAll('.bar')).toHaveLength(2);
    second.unmount();
    render(<LimitMeters sub={AGY} now={Date.now()} model="kimi-k3" />);
    expect(screen.getAllByText(/^Limits: /).map(p => p.textContent)).toEqual(['Limits: Gemini Models', 'Limits: Claude and GPT models']);
  });

  it('shows a plan with one limit for all as before', () => {
    render(<LimitMeters sub={SUBS[0]!} now={Date.now()} model="claude-sonnet-5-5" />);
    expect(screen.queryByText(/^Limits: /)).toBeNull();
    expect(document.querySelectorAll('.gauges')).toHaveLength(1);
  });
});

/* The list said all was well while the employees waited (#2339): Gemini barely used, and the Claude and GPT group they run
   on at the end of its week, its five hours switched off by the provider, who says nothing of them. Made-up numbers. */
const BARELY = { ...GEMINI, windows: [{ name: 'five_hour', utilization: 0.01, resetsAt: '2099-11-19T22:00:00.000Z' }, { name: 'seven_day', utilization: 0.04, resetsAt: '2099-11-24T10:00:00.000Z' }] };
const SILENT = { name: 'five_hour', utilization: null, resetsAt: null };
const WEEK_OUT = { ...OTHERS, windows: [SILENT, { name: 'seven_day', utilization: 1, resetsAt: '2099-11-21T00:00:00.000Z' }] };
const stuck = (spent: typeof WEEK_OUT): SubView => ({
  ...AGY,
  agents: [agentOn('a1', 'claude-opus-5-5'), agentOn('a2', 'claude-sonnet-5-5'), agentOn('a3', 'gemini-4-argon')],
  limits: { status: 'rejected', windows: spent.windows, complete: true, groups: [BARELY, spent] },
  limitsUpdatedAt: undefined,
});

describe('a plan whose employees wait on one of its model groups', () => {
  const GROUP = 'Claude and GPT models';
  /* What the head of the card says of the group: each window it draws, and the words of a refusal no window shows. */
  const inHead = (card: HTMLElement) => ({
    windows: headWindows(card, GROUP).map(w => ({ window: w.querySelector('dt')!.textContent, share: w.querySelector('.pl-value')!.textContent, reset: w.querySelector('.pl-reset')?.textContent ?? null })),
    refusal: [...card.querySelectorAll<HTMLElement>('.pl-limit')].filter(block => block.querySelector('dt')!.textContent === GROUP).map(block => block.querySelector<HTMLElement>('.pl-reset > bdi')!),
  });
  const shown = async (sub: SubView) => {
    serve(sub);
    render(<Subscriptions me={ME} />);
    const row = await waitFor(() => rowOf('Antigravity'));
    const [five, week] = ['five_hour', 'seven_day'].map(name => {
      const { container, unmount } = render(<LimitCell sub={sub} name={name} now={Date.now()} />);
      const text = container.textContent ?? '';
      unmount();
      return text;
    });
    const inRow = [...row.querySelectorAll('td')].map(td => td.textContent ?? '').filter(text => /models:/i.test(text));
    openCards();
    const card = rowOf('Antigravity');
    return { five: five!, week: week!, inRow, card, ...inHead(card) };
  };
  /* The words of the plan's row on a machine's card, while the plan works there and while it does not. */
  const onMachine = (sub: SubView, ready: boolean) => {
    const { container, unmount } = render(<LimitSummary sub={sub} now={Date.now()} ready={ready} />);
    const held = container.querySelector<HTMLElement>('.pl-line > .full > span');
    const said = held && { words: held.textContent, title: held.getAttribute('title') };
    unmount();
    return said;
  };
  const END = '2099-11-21T00:00:00.000Z';
  const left = (now: number) => keepUnits(resetDuration(en, Date.parse(END) - now));
  const heldUntil = (now: number) => `${GROUP}: limit reached, resets in ${left(now)}`;

  it('shows that group with the same numbers and reset in the list and on the card, and nothing for the window the provider said nothing of', async () => {
    /* The list's words and the card's are read at two moments: a clock that stands keeps an hour from passing between. */
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    const sub = stuck(WEEK_OUT);
    const { five, week, inRow, windows, refusal } = await shown(sub);
    expect(inRow).toEqual([week]);
    expect(five).toBe('');
    expect(week).toMatch(/^Claude and GPT models: 100%, limit reached, resets in /);
    expect(windows).toHaveLength(1);
    expect(windows[0]).toMatchObject({ window: `${GROUP}: 7\u00a0days`, share: '100%' });
    expect(windows[0]!.reset).toMatch(/^Limit reached, resets in /);
    expect(week).toBe(`${GROUP}: 100%, ${windows[0]!.reset!.toLowerCase()}`);
    /* The window says the refusal itself. */
    expect(refusal).toEqual([]);
  });

  it('says until when on the card and its machine in the one form of a reset, the exact time in a tooltip', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    const sub = stuck(WEEK_OUT);
    const { card } = await shown(sub);
    const exact = clock('en', END)!;
    expect(heldUntil(Date.now())).toContain('resets in 1\u00a0day 4\u00a0h');
    const said = headWindows(card, GROUP)[0]!.querySelector('.pl-reset > bdi')!;
    expect(said.textContent).toBe(`Limit reached, resets in ${left(Date.now())}`);
    expect(said).toHaveAttribute('title', exact);
    expect(card.textContent).not.toContain(exact);
    expect(onMachine(sub, true)).toEqual({ words: heldUntil(Date.now()), title: exact });
    expect(onMachine(sub, false)).toBeNull();
  });

  it('keeps a refusal that no window shows in sight as the state of the group, naming no reset', async () => {
    const quiet = { ...WEEK_OUT, windows: [SILENT, { name: 'seven_day', utilization: 0.4, resetsAt: END }], complete: true };
    const sub = stuck(quiet);
    expect(limitState(sub, Date.now())).toEqual({ group: quiet, reached: true, resetsAt: null });
    const { five, week, windows, refusal } = await shown(sub);
    expect(five).toBe('Claude and GPT models: limit reached');
    expect(week).toMatch(/^Claude and GPT models: 40%, resets in /);
    expect(windows.map(w => w.window)).toEqual([`${GROUP}: 7\u00a0days`]);
    expect(refusal.map(said => [said.textContent, said.getAttribute('title')])).toEqual([['Limit reached', null]]);
    expect(onMachine(sub, true)).toEqual({ words: 'Claude and GPT models: limit reached', title: null });
  });

  it('draws no window of a refused group that told of none, and still says the group is at its limit', async () => {
    const mute = { ...WEEK_OUT, windows: [SILENT, { name: 'seven_day', utilization: null, resetsAt: null }], complete: true };
    const { five, week, windows, refusal } = await shown(stuck(mute));
    expect([five, week]).toEqual(['Claude and GPT models: limit reached', 'Claude and GPT models: limit reached']);
    expect(windows).toEqual([]);
    expect(refusal.map(said => said.textContent)).toEqual(['Limit reached']);
  });

  it('draws no window a part told nothing of beside one it told, and keeps what the plan does not have and what was never read', () => {
    const week = { name: 'seven_day', utilization: 0.4, resetsAt: END };
    const text = (limits: Limits) => render(<LimitCell sub={{ ...SUBS[0]!, limits, limitsUpdatedAt: undefined }} name="five_hour" now={Date.now()} />).container.textContent;
    /* Told only the week, with more windows maybe: no five hours are shown. */
    expect(text({ status: 'allowed', windows: [week] })).toBe('');
    /* A complete reading without the window says the plan has none. */
    expect(text({ status: 'allowed', windows: [week], complete: true })).toBe('Not on this plan');
    /* Nothing read yet keeps its dash. */
    expect(text({ status: 'allowed', windows: [] })).toBe('\u2013');
    /* A reset told without a share is told. */
    expect(text({ status: 'allowed', windows: [week, { name: 'five_hour', utilization: null, resetsAt: END }] })).toBe('\u2013');
  });

  it('keeps the refusal of a plan with one limit for all in sight in its list, in a window with no share, as a group does', () => {
    const week = { name: 'seven_day', utilization: 0.4, resetsAt: END };
    const cell = (limits: Limits, name: string) => render(<LimitCell sub={{ ...SUBS[0]!, limits, limitsUpdatedAt: undefined }} name={name} now={Date.now()} />).container.textContent;
    /* A reset told without a share, beside a week with room. */
    const told: Limits = { status: 'rejected', windows: [{ name: 'five_hour', utilization: null, resetsAt: END }, week] };
    expect([cell(told, 'five_hour'), cell(told, 'seven_day')]).toEqual([expect.stringMatching(/^limit reached, resets in /), expect.stringMatching(/^40%, resets in /)]);
    /* A complete reading with no week, its five hours with room: they are what the plan waits on, as its card says
       (#2347), and the week stays what the plan does not have. */
    const five: Limits = { status: 'rejected', windows: [{ ...week, name: 'five_hour' }], complete: true };
    expect([cell(five, 'five_hour'), cell(five, 'seven_day')]).toEqual([expect.stringMatching(/^40%, limit reached, resets in /), 'Not on this plan']);
  });

  /* What a cell of the list says of its window, the marks of its bar, and the words that the limit is reached with their
     tooltip. */
  const listed = (sub: SubView, name: string) => {
    const { container, unmount } = render(<LimitCell sub={sub} name={name} now={Date.now()} />);
    const held = [...container.querySelectorAll<HTMLElement>('.limit-held')].map(words => ({ words: words.textContent, title: words.querySelector('[title]')?.getAttribute('title') ?? null }));
    const said = { words: container.textContent, bar: container.querySelector('.bar')?.className ?? null, held };
    unmount();
    return said;
  };
  const SOONER = '2099-11-20T00:00:00.000Z';
  const half = (name: string, utilization: number, resetsAt: string) => ({ name, utilization, resetsAt });

  it('shows a refusal with every window below its end in the list as on the card: the same window, pink, with the same words and reset (#2347)', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    const refused = { ...WEEK_OUT, windows: [half('five_hour', 0.4, SOONER), half('seven_day', 0.75, END)] };
    const sub = stuck(refused);
    const { five, week, windows, refusal, card } = await shown(sub);
    expect(windows[1]!.reset).toBe(`Limit reached, resets in ${left(Date.now())}`);
    expect(headWindows(card, GROUP)[1]!.querySelector('.bar')!.className).toBe('bar hi max');
    expect(refusal).toEqual([]);
    const words = `limit reached, resets in ${left(Date.now())}`;
    expect(week).toBe(`${GROUP}: 75%, ${words}`);
    expect(listed(sub, 'seven_day')).toEqual({ words: week, bar: 'bar hi max', held: [{ words, title: clock('en', END) }] });
    /* The window with room keeps its own words and bar. */
    expect(five).toMatch(/^Claude and GPT models: 40%, resets in /);
    expect(listed(sub, 'five_hour')).toMatchObject({ bar: 'bar', held: [] });
    expect(onMachine(sub, true)).toEqual({ words: heldUntil(Date.now()), title: clock('en', END) });
  });

  it('says the same of a plan with one limit for all, in the window it waits on', () => {
    const limits: Limits = { status: 'rejected', windows: [half('five_hour', 0.4, SOONER), half('seven_day', 0.75, END)] };
    const sub = { ...SUBS[0]!, limits, limitsUpdatedAt: undefined };
    expect(listed(sub, 'seven_day')).toMatchObject({ words: expect.stringMatching(/^75%, limit reached, resets in /), bar: 'bar hi max' });
    expect(listed(sub, 'five_hour')).toMatchObject({ words: expect.stringMatching(/^40%, resets in /), bar: 'bar', held: [] });
  });

  it('says it in the list too where the window the plan waits on has no column there', () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    const limits: Limits = { status: 'rejected', windows: [half('five_hour', 0.4, SOONER), half('seven_day', 0.5, SOONER), half('seven_day_opus', 0.8, END)] };
    const sub = { ...SUBS[0]!, limits, limitsUpdatedAt: undefined };
    const words = `limit reached, resets in ${left(Date.now())}`;
    /* The week keeps its share and reset, and says under them that the limit is reached, until when. */
    expect(listed(sub, 'seven_day')).toEqual({ words: expect.stringMatching(/^50%, resets in .*limit reached, resets in /), bar: 'bar', held: [{ words, title: clock('en', END) }] });
    expect(listed(sub, 'five_hour')).toMatchObject({ bar: 'bar', held: [] });
  });

  it('keeps a window the plan does not have as such, and says the refusal under a window it has, where it waits on neither', () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    /* A complete reading with no week: the plan waits on its Opus week, which has no column in the list. */
    const limits: Limits = { status: 'rejected', complete: true, windows: [half('five_hour', 0.4, SOONER), half('seven_day_opus', 0.8, END)] };
    const sub = { ...SUBS[0]!, limits, limitsUpdatedAt: undefined };
    const words = `limit reached, resets in ${left(Date.now())}`;
    expect(listed(sub, 'seven_day')).toEqual({ words: 'Not on this plan', bar: null, held: [] });
    expect(listed(sub, 'five_hour')).toEqual({ words: expect.stringMatching(/^40%, resets in .*limit reached, resets in /), bar: 'bar', held: [{ words, title: clock('en', END) }] });
  });

  it("says it on an employee's card too, in the window the plan waits on, in the words of the plan's card", () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => { vi.useRealTimers(); });
    const refused = { ...WEEK_OUT, windows: [half('five_hour', 0.4, SOONER), half('seven_day', 0.75, END)] };
    const { container } = render(<LimitMeters sub={stuck(refused)} now={Date.now()} model="claude-opus-5-5" />);
    const gauges = [...container.querySelectorAll<HTMLElement>('.gauge')];
    expect(gauges.map(gauge => gauge.querySelector('.bar')!.className)).toEqual(['bar', 'bar hi max']);
    const said = gauges[1]!.querySelector('.limit-held > bdi')!;
    expect(said.textContent).toBe(`Limit reached, resets in ${left(Date.now())}`);
    expect(said).toHaveAttribute('title', clock('en', END)!);
    expect(gauges[0]!.querySelector('.limit-held')).toBeNull();
    /* The window says it: no line over the windows says it twice. */
    expect(container.querySelector('.part-note')).toBeNull();
  });

  it("keeps the words over an employee's windows where none of them stops, in the ink of a refusal", () => {
    const quiet = { ...WEEK_OUT, windows: [SILENT, half('seven_day', 0.4, END)] };
    const { container } = render(<LimitMeters sub={stuck(quiet)} now={Date.now()} model="claude-opus-5-5" />);
    expect(container.querySelector('.part-note.limit-held')).toHaveTextContent(/^Limit reached$/);
    expect(container.querySelector('.bar')!.className).toBe('bar');
    expect(container.querySelector('.gauge .limit-held')).toBeNull();
  });

  it('draws the window a refused plan waits on at its end in the head of its card, whatever share it last read (#2345)', () => {
    const five: Limits = { status: 'rejected', windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: END }], complete: true };
    const { container } = render(<PlanHeadLimits sub={{ ...SUBS[0]!, limits: five, limitsUpdatedAt: undefined }} now={Date.now()} />);
    const spent = [...container.querySelectorAll<HTMLElement>('.pl-limit.full')];
    expect(spent).toHaveLength(1);
    expect(spent[0]!.querySelector('.pl-reset')).toHaveTextContent(/^Limit reached/);
    /* Its bar keeps the share it read, in the pink of a limit at its end. */
    expect(spent[0]!.querySelector('.bar')!.className).toBe('bar max');
    expect(spent[0]!.querySelector('.bar > i')!.getAttribute('style')).toBe('width: 40%;');
  });

  it('writes the refusal in pink ink at 100% too in the list (EN and RU), on the employee card, and when an off-list window is full (#2351)', () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2099-11-19T20:00:00.000Z'));
    onTestFinished(() => {
      localStorage.removeItem('hh-lang');
      vi.useRealTimers();
    });
    const sub = stuck(WEEK_OUT);
    const words = `limit reached, resets in ${left(Date.now())}`;
    expect(listed(sub, 'seven_day')).toEqual({
      words: `${GROUP}: 100%, ${words}`,
      bar: 'bar max',
      held: [{ words, title: clock('en', END) }],
    });

    const emp = render(<LimitMeters sub={sub} now={Date.now()} model="claude-opus-5-5" />);
    const gauge = emp.container.querySelector<HTMLElement>('.gauge')!;
    expect(gauge.querySelector('.bar')!.className).toBe('bar max');
    const empSaid = gauge.querySelector('.limit-held > bdi')!;
    expect(empSaid.textContent).toBe(`Limit reached, resets in ${left(Date.now())}`);
    expect(empSaid).toHaveAttribute('title', clock('en', END)!);
    expect(emp.container.querySelector('.part-note')).toBeNull();
    emp.unmount();

    const opusFull: Limits = { status: 'rejected', windows: [half('five_hour', 0.4, SOONER), half('seven_day', 0.5, SOONER), half('seven_day_opus', 1, END)] };
    expect(listed({ ...SUBS[0]!, limits: opusFull, limitsUpdatedAt: undefined }, 'seven_day')).toEqual({
      words: expect.stringMatching(/^50%, resets in .*limit reached, resets in /),
      bar: 'bar',
      held: [{ words, title: clock('en', END) }],
    });

    localStorage.setItem('hh-lang', 'ru');
    const ruCell = render(<LanguageProvider><LimitCell sub={sub} name="seven_day" now={Date.now()} /></LanguageProvider>);
    expect(ruCell.container.textContent).toMatch(/^Claude and GPT models: 100%, лимит исчерпан, до сброса /);
    expect(ruCell.container.querySelector('.limit-held')).toHaveTextContent(/^лимит исчерпан, до сброса /);
  });
});
