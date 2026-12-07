import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { nextSubscriptionResetAt, subscriptionFullness, subscriptionShare, type WorldLiveSubscription } from '@hornhoof/protocol/world';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { WorldSideCards, type WorldSelection } from '../src/screens/WorldSideCards';
import { clock } from '../src/ui/subscription';
import { buildDepartmentFocus } from '../src/world/department-focus';
import { createHornhoofLiveFixture, syncLiveSnapshotToCity } from '../src/world/live-sync';
import { createResidentSimulation } from '../src/world/residents';
import { generateWorldTerrain } from '../src/world/terrain-engine';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';
import { DEV_ORG, ME, mockApi } from './api-mock';

function buildFixtureScene() {
  const live = createHornhoofLiveFixture();
  const map = generateWorldTerrain(EGYPT_WORLD_PACK, { seed: live.company.seed, mapSize: 100 });
  const synced = syncLiveSnapshotToCity(EGYPT_WORLD_PACK, map, live);
  const sim = createResidentSimulation(EGYPT_WORLD_PACK, synced.city, live);
  return { live, synced, sim };
}

describe('Stage 8 WorldSideCards (all 6 entity cards + Department Mode)', () => {
  it('renders employee/house, subscription, machine, goal, statue, orchestrator, and department cards cleanly', () => {
    const { live, synced, sim } = buildFixtureScene();
    const enrichedLive = {
      ...live,
      subscriptions: live.subscriptions.map((s, idx) =>
        idx === 0 ? { ...s, resetsAt: '2026-11-22T18:30:00.000Z' } : s,
      ),
      goals: live.goals.map((g, idx) =>
        idx === 0
          ? {
              ...g,
              childGoalsTotal: 2,
              childGoalsReached: 1,
              childGoals: [
                { id: 'cg-1', number: 101, title: 'Ship core engine', status: 'reached' as const },
                { id: 'cg-2', number: 102, title: 'Ship Egypt theme UI', status: 'active' as const },
              ],
            }
          : g,
      ),
    };
    mockApi({
      'GET /api/agents/:id': [404, { error: { code: 'not_found', message: 'Not found' } }],
      'GET /api/agents/:id/events': [200, { events: [], state: { ready: true, reason: null, busy: false, runningJobId: null, queued: 0 } }],
    });

    const baseProps = {
      me: ME,
      org: DEV_ORG,
      snapshot: enrichedLive,
      departmentFocus: null,
      residents: sim.residents,
      wakeStatus: null,
      canRelocateBuilding: () => true,
      onClose: vi.fn(),
      onSelectAgent: vi.fn(),
      onSelectDepartment: vi.fn(),
      onWakeAgent: vi.fn(),
      onStartRelocate: vi.fn(),
      onOpenAgent: vi.fn(),
      onOpenOrchestrator: vi.fn(),
      onOpenTask: vi.fn(),
      onOpenGoal: vi.fn(),
      onOpenTracker: vi.fn(),
      onOpenTab: vi.fn(),
      onHire: vi.fn(),
    };

    /* 1. House / Employee side card (level, task, wake, open agent window; no obsolete quick chat box). */
    const firstAgent = enrichedLive.agents.find(a => a.currentTask !== null) ?? enrichedLive.agents[0]!;
    const agentSel: WorldSelection = { kind: 'agent', agentId: firstAgent.id };
    const { rerender } = render(
      <LanguageProvider>
        <WorldSideCards {...baseProps} selection={agentSel} />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'agent');
    expect(screen.getByTestId('world-card-level')).toHaveTextContent(`Lv ${firstAgent.level}`);
    expect(screen.queryByTestId('world-agent-quick-chat')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open agent window' })).toBeInTheDocument();

    /* 2. Subscription card (remaining limit, reset time, working agents). */
    const subBuilding = synced.city.buildings.find(b => b.kind === 'supply')!;
    const subId = subBuilding.entityId ?? enrichedLive.subscriptions[0]!.id;
    rerender(
      <LanguageProvider>
        <WorldSideCards {...baseProps} selection={{ kind: 'subscription', subscriptionId: subId, building: subBuilding }} />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'subscription');
    const subRemainingText = screen.getByTestId('world-sub-remaining').textContent ?? '';
    const expectedSubPct = parseInt(subRemainingText, 10);
    const subBarWidth = parseFloat(screen.getByTestId('world-sub-bar').querySelector<HTMLElement>('i')!.style.width);
    expect(subBarWidth).toBe(expectedSubPct);
    expect(subBarWidth).toBeGreaterThanOrEqual(0);
    expect(subBarWidth).toBeLessThanOrEqual(100);

    /* 3. Machine hub card (connection, load, hosted agents). */
    const machineBuilding = synced.city.buildings.find(b => b.kind === 'district_hub')!;
    const machineId = machineBuilding.entityId ?? enrichedLive.machines[0]!.id;
    rerender(
      <LanguageProvider>
        <WorldSideCards {...baseProps} selection={{ kind: 'machine', machineId, building: machineBuilding }} />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'machine');
    expect(screen.getByTestId('world-machine-load')).toBeInTheDocument();
    const machineBarWidth = parseFloat(screen.getByTestId('world-side-card').querySelector<HTMLElement>('.bar i')!.style.width);
    expect(machineBarWidth).toBeGreaterThanOrEqual(0);
    expect(machineBarWidth).toBeLessThanOrEqual(100);

    /* 4. Goal monument card (progress + subgoals list). */
    const goalBuilding = synced.city.buildings.find(b => b.kind === 'monument')!;
    const goalId = enrichedLive.goals[0]!.id;
    rerender(
      <LanguageProvider>
        <WorldSideCards {...baseProps} selection={{ kind: 'goal', goalId, building: goalBuilding }} />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'goal');
    expect(screen.getByText(/Ship core engine/)).toBeInTheDocument();
    expect(screen.getByText(/Ship Egypt theme UI/)).toBeInTheDocument();
    const goalBarWidth = parseFloat(screen.getByTestId('world-side-card').querySelector<HTMLElement>('.bar i')!.style.width);
    expect(goalBarWidth).toBeGreaterThanOrEqual(0);
    expect(goalBarWidth).toBeLessThanOrEqual(100);

    /* 5. Statue card (department completed tasks + open department mode button). */
    const statueBuilding = synced.city.buildings.find(b => b.kind === 'statue')!;
    rerender(
      <LanguageProvider>
        <WorldSideCards
          {...baseProps}
          selection={{ kind: 'statue', departmentId: statueBuilding.departmentId!, building: statueBuilding }}
        />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'statue');
    expect(screen.getByTestId('world-statue-tasks')).toBeInTheDocument();
    const statueBarWidth = parseFloat(screen.getByTestId('world-side-card').querySelector<HTMLElement>('.bar i')!.style.width);
    expect(statueBarWidth).toBeGreaterThanOrEqual(0);
    expect(statueBarWidth).toBeLessThanOrEqual(100);

    /* 6. Orchestrator residence card (residence stats + open orchestrator; no obsolete quick chat box). */
    const resBuilding = synced.city.buildings.find(b => b.kind === 'residence')!;
    rerender(
      <LanguageProvider>
        <WorldSideCards {...baseProps} selection={{ kind: 'orchestrator', building: resBuilding }} />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'orchestrator');
    expect(screen.queryByTestId('world-agent-quick-chat')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open orchestrator' })).toBeInTheDocument();

    /* 7. Department Mode card (static Hornhoof hierarchy graph, road routes, tasks, pipeline, close). */
    const devDept = enrichedLive.departments[0]!;
    const devAgents = enrichedLive.agents.filter(a => a.departmentId === devDept.id);
    const enrichedOrg = {
      ...DEV_ORG,
      departments: [
        {
          ...DEV_ORG.departments[0]!,
          id: devDept.id,
          name: devDept.name,
          roleCode: devDept.roleCode,
          products: [
            { id: 'prod-core', name: 'Hornhoof Core', repository: null },
            { id: 'prod-engine', name: 'World Engine', repository: null },
          ],
          teams: [
            { id: 'team-turnkey', name: 'Turnkey Squad', about: 'End-to-end delivery', stage: 0, gate: false, turnkey: true },
          ],
          people: [
            {
              id: 'p-ceo',
              name: 'Ivan',
              email: 'ivan@hornhoof.example',
              title: 'CEO',
              status: 'active' as const,
              isOwner: true,
              access: { whole: true, departments: [], teams: [] },
            },
          ],
          employees: devAgents.map(a => ({
            ...DEV_ORG.departments[0]!.employees[0]!,
            id: a.id,
            name: a.name,
            kind: a.kind === 'head' ? ('head' as const) : ('worker' as const),
            turnkey: a.isTurnkey,
            teamId: a.isTurnkey ? 'team-turnkey' : null,
            roleId: a.roleKey,
          })),
        },
      ],
    };
    const focus = buildDepartmentFocus(synced.city, sim.residents, devDept.id, { departmentIndex: 0 });
    rerender(
      <LanguageProvider>
        <WorldSideCards
          {...baseProps}
          org={enrichedOrg}
          selection={{ kind: 'department', departmentId: devDept.id }}
          departmentFocus={focus}
        />
      </LanguageProvider>,
    );
    expect(screen.getByTestId('world-side-card')).toHaveAttribute('data-card-kind', 'department');
    expect(screen.getByTestId('world-dept-hierarchy')).toBeInTheDocument();
    expect(screen.getByTestId('world-dept-subdepts')).toHaveTextContent('Hornhoof Core');
    expect(screen.getByTestId('world-dept-subdepts')).toHaveTextContent('World Engine');
    expect(screen.getByTestId('world-dept-people')).toHaveTextContent('Ivan');
    expect(screen.getByTestId('world-dept-hierarchy')).toHaveTextContent('Turnkey Squad');
    expect(screen.getByTestId('world-dept-workpaths')).toBeInTheDocument();
    expect(screen.getByTestId('world-dept-workpaths')).not.toHaveTextContent('head guidance');
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(baseProps.onClose).toHaveBeenCalledTimes(1);

    /* Russian locale localizes short levels to "ур. N" with zero English "Lv" leaks or legacy head-guidance legend. */
    localStorage.setItem('hh-lang', 'ru');
    try {
      rerender(
        <LanguageProvider key="ru">
          <WorldSideCards
            {...baseProps}
            org={enrichedOrg}
            selection={{ kind: 'department', departmentId: devDept.id }}
            departmentFocus={focus}
          />
        </LanguageProvider>,
      );
      const ruCardText = screen.getByTestId('world-side-card').textContent ?? '';
      expect(ruCardText).toContain('Иерархия отдела');
      expect(ruCardText).toContain('Подотделы и продукты');
      expect(ruCardText).toContain('ур. ');
      expect(ruCardText).not.toMatch(/\bLv\s+\d+/);
      expect(ruCardText).not.toContain('Направление от главы отдела');
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('keeps zero theme-specific words in WorldMapView, WorldSideCards and org-fallback', () => {
    const forbidden = /\b(egypt|pharaoh|nile|pyramid|obelisk|dungeon|papyrus)\b/i;
    for (const rel of ['src/screens/WorldMapView.tsx', 'src/screens/WorldSideCards.tsx', 'src/world/org-fallback.ts']) {
      const src = readFileSync(resolve(process.cwd(), rel), 'utf8');
      expect(forbidden.test(src), `unexpected theme word in ${rel}`).toBe(false);
    }
  });
});

/* The card on the map said «Remaining limit 0%», «Wed 05:07 PM» and one employee, while the plan's card said 100% used,
   how long until the reset and four (#2339). Made-up numbers. */
describe("the map's card of a plan", () => {
  const NOW = '2099-11-19T20:00:00.000Z';
  const END = '2099-11-21T00:00:00.000Z';
  const GROUP = 'Claude and GPT models';
  const open = (over: Partial<WorldLiveSubscription>) => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(NOW));
    onTestFinished(() => { vi.useRealTimers(); });
    const { live, synced, sim } = buildFixtureScene();
    const building = synced.city.buildings.find(b => b.kind === 'supply')!;
    const id = building.entityId!;
    const plan = { ...live.subscriptions.find(s => s.id === id)!, active: true, resetsAt: END, ...over };
    const snapshot = { ...live, subscriptions: [plan] };
    const onSelectAgent = vi.fn();
    const view = render(
      <LanguageProvider>
        <WorldSideCards me={ME} org={DEV_ORG} snapshot={snapshot} selection={{ kind: 'subscription', subscriptionId: id, building }} departmentFocus={null} residents={sim.residents} wakeStatus={null}
          canRelocateBuilding={() => false} onClose={vi.fn()} onSelectAgent={onSelectAgent} onSelectDepartment={vi.fn()} onWakeAgent={vi.fn()} onStartRelocate={vi.fn()} onOpenAgent={vi.fn()} onOpenOrchestrator={vi.fn()} />
      </LanguageProvider>,
    );
    const card = screen.getByTestId('world-side-card');
    const badge = () => card.querySelector('.world-card-badge')?.textContent ?? null;
    const used = () => screen.queryByTestId('world-sub-remaining')?.closest('.world-metric-row')?.textContent?.replace(/\u00a0/g, ' ') ?? null;
    const bar = () => screen.queryByTestId('world-sub-bar');
    return { ...view, card, badge, used, bar, live, onSelectAgent };
  };
  const share = (used: number | null, reached: boolean, group: string | null = GROUP, readAt: string | null = null) => ({ group, used, reached, readAt });

  it("says the group's share used, with the bar of the list, and until when in the one form of a reset", () => {
    const { card, badge, used, bar } = open({ fullness: 0, exhausted: true, share: share(1, true) });
    expect(used()).toBe(`${GROUP}: 100% used`);
    expect(badge()).toBe('100%');
    expect(bar()).toHaveClass('bar', 'max');
    expect(bar()!.querySelector('i')!.style.width).toBe('100%');
    expect(bar()).toHaveAttribute('aria-valuenow', '100');
    expect(card.textContent).not.toContain('Remaining');
    const reset = screen.getByTestId('world-sub-reset');
    expect(reset.textContent).toBe('resets in 1\u00a0day 4\u00a0h');
    expect(reset.querySelector('[title]')).toHaveAttribute('title', clock('en', END)!);
    expect(card.textContent).not.toContain(clock('en', END));
    const note = card.querySelector('p[title]')!;
    expect(note.textContent).toBe('Limit reached, resets in 1\u00a0day 4\u00a0h');
    expect(note).toHaveClass('limit-held');
    expect(note).toHaveAttribute('title', clock('en', END)!);
  });

  it('writes the refusal at 100% in Russian too, and drives the bar width, share and reset from the refusal window rather than an expired fuller window (#2351)', () => {
    localStorage.setItem('hh-lang', 'ru');
    onTestFinished(() => { localStorage.removeItem('hh-lang'); });
    const fullRu = open({ fullness: 0, exhausted: true, share: share(1, true) });
    const ruNote = fullRu.card.querySelector('p.limit-held')!;
    expect(ruNote.textContent).toMatch(/^Лимит исчерпан, до сброса /);
    expect(ruNote).toHaveAttribute('title', clock('ru', END)!);
    fullRu.unmount();

    localStorage.setItem('hh-lang', 'en');
    const nowMs = Date.parse(NOW);
    const plan = {
      status: 'ready',
      kind: 'personal',
      provider: 'antigravity' as const,
      agents: [{ model: 'claude-opus-5-5' }],
      limitsUpdatedAt: '2099-11-19T19:58:00.000Z',
      limits: {
        status: 'rejected' as const,
        windows: [
          { name: 'five_hour', utilization: 0.85, resetsAt: '2099-11-19T19:59:00.000Z' },
          { name: 'seven_day', utilization: 0.4, resetsAt: END },
        ],
        groups: [
          {
            name: GROUP,
            about: 'Models: Claude Opus',
            status: 'rejected' as const,
            windows: [
              { name: 'five_hour', utilization: 0.85, resetsAt: '2099-11-19T19:59:00.000Z' },
              { name: 'seven_day', utilization: 0.4, resetsAt: END },
            ],
          },
        ],
      },
    };
    const full = subscriptionFullness(plan, nowMs);
    const { card, used, badge, bar } = open({
      fullness: full.fullness,
      exhausted: full.exhausted,
      active: full.active,
      resetsAt: nextSubscriptionResetAt(plan, nowMs),
      share: subscriptionShare(plan, nowMs),
    });
    expect(used()).toBe(`${GROUP}: 40% used`);
    expect(badge()).toBe('40%');
    expect(bar()!.querySelector('i')!.style.width).toBe('40%');
    expect(bar()).toHaveClass('bar', 'max');
    const enNote = card.querySelector('p.limit-held')!;
    expect(enNote.textContent).toBe('Limit reached, resets in 1\u00a0day 4\u00a0h');
    expect(screen.getByTestId('world-sub-reset').textContent).toBe('resets in 1\u00a0day 4\u00a0h');
  });

  it('keeps the share of a refused group that no window shows full, and says it is at its limit', () => {
    const { card, used, badge, bar } = open({ fullness: 0, exhausted: true, share: share(0.4, true) });
    expect(used()).toBe(`${GROUP}: 40% used`);
    expect(badge()).toBe('40%');
    expect(bar()!.querySelector('i')!.style.width).toBe('40%');
    /* The share it read, in the pink of a limit at its end, as on the plan's card (#2347). */
    expect(bar()).toHaveClass('bar', 'max');
    const note = card.querySelector('p[title]')!;
    expect(note.textContent).toBe('Limit reached, resets in 1\u00a0day 4\u00a0h');
    expect(note).toHaveClass('limit-held');
    expect(note).toHaveAttribute('title', clock('en', END)!);
  });

  it('draws no share where none was told: the limit reached in words, or no reading yet', () => {
    const held = open({ fullness: 0, exhausted: true, share: share(null, true) });
    expect(held.used()).toBe(`${GROUP}: limit reached`);
    expect(held.card.querySelector('.limit-held')).toHaveTextContent(/^limit reached$/);
    expect(held.badge()).toBeNull();
    expect(held.bar()).toBeNull();
    held.unmount();
    const unread = open({ fullness: 1, exhausted: false, resetsAt: null, share: share(null, false, null) });
    expect(unread.used()).toBe('Limits: No reading yet');
    expect(unread.bar()).toBeNull();
    expect(screen.getByTestId('world-sub-reset').textContent).toBe('No scheduled refill');
  });

  it('says how long ago an old share was read, and what an API key or a plan that does not work has none of', () => {
    const old = open({ fullness: 1, resetsAt: null, share: share(0.3, false, null, '2099-11-19T17:00:00.000Z') });
    expect(old.used()).toBe('Limits: 30% used, 3 h ago');
    old.unmount();
    const key = open({ kind: 'api_key', fullness: 1, resetsAt: null, share: share(null, false, null) });
    expect(within(key.card).getByText('Pay as you go, no plan limits')).toBeInTheDocument();
    expect(key.badge()).toBeNull();
    expect(key.used()).toBeNull();
    key.unmount();
    const signedOut = open({ status: 'needs_login', active: false, fullness: 0, resetsAt: null, share: share(null, false, null) });
    expect(signedOut.used()).toBeNull();
    expect(signedOut.badge()).toBeNull();
  });

  it('reads a share from the fill of a snapshot that gives none', () => {
    const { used, badge } = open({ fullness: 0.84, share: undefined });
    expect(used()).toBe('Limits: 16% used');
    expect(badge()).toBe('16%');
  });

  it("lists the employees of the plan as its card does, opening those who stand on the map", () => {
    const there = createHornhoofLiveFixture().agents[0]!;
    const { card, onSelectAgent } = open({ share: share(1, true), agents: [{ id: there.id, name: there.name }, { id: 'a-own', name: 'Ava' }] });
    expect(within(card).getByRole('heading', { name: 'Working on this subscription (2)' })).toBeInTheDocument();
    const [first, second] = within(card).getAllByRole('listitem');
    fireEvent.click(within(first!).getByRole('button', { name: there.name }));
    expect(onSelectAgent).toHaveBeenCalledWith(there.id);
    expect(first).toHaveTextContent(`Lv ${there.level}`);
    expect(second!.textContent).toBe('Ava');
    expect(within(second!).queryByRole('button')).toBeNull();
  });
});

