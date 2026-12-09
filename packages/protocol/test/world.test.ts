import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { limitState } from '../src/index.js';
import {
  ALL_HORNHOOF_ROLE_KEYS,
  HUMAN_WAKE_COOLDOWN_MS,
  MAX_AGENT_LEVEL,
  agentLevelFromAcceptedTasks,
  agentLevelThreshold,
  classifyAgentRole,
  departmentStageFromAcceptedTasks,
  departmentStatuesFromAcceptedTasks,
  deriveResidentLiveState,
  deriveWorldMode,
  flophouseStageFromCalls,
  goalMonumentProgress,
  houseStageFromLevel,
  machinePowerTier,
  nextLevelProgress,
  nextSubscriptionResetAt,
  outfitTierFromLevel,
  residenceStageFromAcceptedTasks,
  subscriptionFullness,
  subscriptionShare,
} from '../src/world.js';

describe('canonical world formulas (single source of truth)', () => {
  it('computes agent level thresholds round(2 * (L - 1)^1.8) across levels 1..30', () => {
    expect(MAX_AGENT_LEVEL).toBe(30);
    expect(agentLevelThreshold(1)).toBe(0);
    expect(agentLevelThreshold(2)).toBe(2);
    expect(agentLevelThreshold(3)).toBe(7);
    expect(agentLevelThreshold(4)).toBe(14);
    expect(agentLevelThreshold(5)).toBe(24);
    expect(agentLevelThreshold(6)).toBe(36);
    expect(agentLevelThreshold(7)).toBe(50);
    expect(agentLevelThreshold(30)).toBe(Math.round(2 * Math.pow(29, 1.8)));

    expect(agentLevelFromAcceptedTasks(0)).toBe(1);
    expect(agentLevelFromAcceptedTasks(1)).toBe(1);
    expect(agentLevelFromAcceptedTasks(2)).toBe(2);
    expect(agentLevelFromAcceptedTasks(6)).toBe(2);
    expect(agentLevelFromAcceptedTasks(7)).toBe(3);
    expect(agentLevelFromAcceptedTasks(11)).toBe(3);
    /* Hornhoof team top performers (44-48 accepted tasks) sit at Lv 6, reaching Lv 7 at 50 tasks. */
    expect(agentLevelFromAcceptedTasks(44)).toBe(6);
    expect(agentLevelFromAcceptedTasks(48)).toBe(6);
    expect(agentLevelFromAcceptedTasks(50)).toBe(7);
    expect(agentLevelFromAcceptedTasks(10_000)).toBe(30);

    const p48 = nextLevelProgress(48);
    expect(p48).toEqual({ level: 6, currentThreshold: 36, nextThreshold: 50, remaining: 2 });
    const pMax = nextLevelProgress(999);
    expect(pMax).toEqual({ level: 30, currentThreshold: 858, nextThreshold: null, remaining: 0 });
  });

  it('maps house stages from agent level and department stages from accepted tasks', () => {
    expect(houseStageFromLevel(1, 10)).toBe(1);
    expect(houseStageFromLevel(6, 10)).toBeGreaterThanOrEqual(2);
    expect(houseStageFromLevel(30, 10)).toBe(10);

    expect(departmentStageFromAcceptedTasks(0, 10)).toBe(1);
    expect(departmentStageFromAcceptedTasks(10, 10)).toBe(2);
    expect(departmentStageFromAcceptedTasks(250, 10)).toBeGreaterThanOrEqual(5);
    expect(departmentStageFromAcceptedTasks(5000, 10)).toBe(10);
  });

  it('advances department statues every 100 accepted tasks, 20 stages per statue, keeping finished ones and starting larger next', () => {
    expect(departmentStatuesFromAcceptedTasks(0, 20, 100)).toEqual([]);
    expect(departmentStatuesFromAcceptedTasks(99, 20, 100)).toEqual([]);
    expect(departmentStatuesFromAcceptedTasks(100, 20, 100)).toEqual([
      { index: 1, stage: 1, maxStage: 20, completed: false, sizeTier: 1, span: 1 },
    ]);
    expect(departmentStatuesFromAcceptedTasks(2000, 20, 100)).toEqual([
      { index: 1, stage: 20, maxStage: 20, completed: true, sizeTier: 1, span: 1 },
    ]);
    expect(departmentStatuesFromAcceptedTasks(2100, 20, 100)).toEqual([
      { index: 1, stage: 20, maxStage: 20, completed: true, sizeTier: 1, span: 1 },
      { index: 2, stage: 1, maxStage: 20, completed: false, sizeTier: 2, span: 2 },
    ]);
    expect(departmentStatuesFromAcceptedTasks(4500, 20, 100)).toEqual([
      { index: 1, stage: 20, maxStage: 20, completed: true, sizeTier: 1, span: 1 },
      { index: 2, stage: 20, maxStage: 20, completed: true, sizeTier: 2, span: 2 },
      { index: 3, stage: 5, maxStage: 20, completed: false, sizeTier: 3, span: 3 },
    ]);
  });

  it('computes ruler residence across 5 canonical stages from company accepted tasks', () => {
    expect(residenceStageFromAcceptedTasks(0)).toEqual({ stage: 1, maxStage: 5, tierKey: 'camp' });
    expect(residenceStageFromAcceptedTasks(60)).toEqual({ stage: 2, maxStage: 5, tierKey: 'mud_house' });
    expect(residenceStageFromAcceptedTasks(944)).toEqual({ stage: 3, maxStage: 5, tierKey: 'stone_house' });
    expect(residenceStageFromAcceptedTasks(1500)).toEqual({ stage: 4, maxStage: 5, tierKey: 'columned_hall' });
    expect(residenceStageFromAcceptedTasks(6000)).toEqual({ stage: 5, maxStage: 5, tierKey: 'grand_residence' });
  });

  it('computes monument height from numeric target, child goals fallback, task ratio fallback, and reached celebration', () => {
    const numeric = goalMonumentProgress({
      status: 'active',
      targetValue: 1_000_000,
      currentValue: 400_000,
      childGoalsTotal: 5,
      childGoalsReached: 1,
      tasksTotal: 10,
      tasksDone: 1,
    });
    expect(numeric.progress).toBeCloseTo(0.4, 6);
    expect(numeric.reached).toBe(false);
    expect(numeric.celebrating).toBe(false);
    expect(numeric.stage).toBe(4);

    const byChildren = goalMonumentProgress({
      status: 'active',
      targetValue: null,
      currentValue: null,
      childGoalsTotal: 4,
      childGoalsReached: 3,
      tasksTotal: 20,
      tasksDone: 2,
    });
    expect(byChildren.progress).toBeCloseTo(0.75, 6);
    expect(byChildren.stage).toBe(8);

    const byTasks = goalMonumentProgress({
      status: 'active',
      targetValue: null,
      currentValue: null,
      childGoalsTotal: 0,
      childGoalsReached: 0,
      tasksTotal: 94,
      tasksDone: 91,
    });
    expect(byTasks.progress).toBeCloseTo(91 / 94, 6);
    expect(byTasks.stage).toBe(10);

    const reached = goalMonumentProgress({
      status: 'reached',
      targetValue: 100,
      currentValue: 80,
      childGoalsTotal: 0,
      childGoalsReached: 0,
      tasksTotal: 0,
      tasksDone: 0,
    });
    expect(reached.progress).toBe(1);
    expect(reached.reached).toBe(true);
    expect(reached.celebrating).toBe(true);
    expect(reached.stage).toBe(10);
  });

  it('computes supply fullness from remaining subscription limits', () => {
    const now = Date.parse('2026-11-21T19:00:00Z');
    const fresh = new Date(now - 60_000).toISOString();
    const future = new Date(now + 3_600_000).toISOString();

    expect(subscriptionFullness({ status: 'needs_login', limits: null, limitsUpdatedAt: null }, now)).toEqual({
      fullness: 0,
      exhausted: true,
      active: false,
    });

    expect(
      subscriptionFullness(
        {
          status: 'ready',
          limits: {
            status: 'allowed',
            windows: [
              { name: '5h', utilization: 0.25, resetsAt: future },
              { name: '7d', utilization: 0.6, resetsAt: future },
            ],
          },
          limitsUpdatedAt: fresh,
        },
        now,
      ),
    ).toEqual({
      fullness: 0.4,
      exhausted: false,
      active: true,
    });

    expect(
      subscriptionFullness(
        {
          status: 'ready',
          limits: {
            status: 'rejected',
            windows: [{ name: '5h', utilization: 1, resetsAt: future }],
          },
          limitsUpdatedAt: fresh,
        },
        now,
      ),
    ).toEqual({
      fullness: 0,
      exhausted: true,
      active: true,
    });

    /* Expired reset window restores fullness. */
    expect(
      subscriptionFullness(
        {
          status: 'ready',
          limits: {
            status: 'rejected',
            windows: [{ name: '5h', utilization: 1, resetsAt: new Date(now - 10_000).toISOString() }],
          },
          limitsUpdatedAt: fresh,
        },
        now,
      ),
    ).toEqual({
      fullness: 1,
      exhausted: false,
      active: true,
    });
  });

  it('sizes machine hubs by cores/RAM, scales flophouses by one-shot calls, and derives worldMode', () => {
    expect(machinePowerTier(4, 8 * 1024 ** 3).span).toBe(2);
    expect(machinePowerTier(8, 24 * 1024 ** 3).span).toBe(3);
    expect(machinePowerTier(16, 64 * 1024 ** 3).span).toBe(4);

    expect(flophouseStageFromCalls(0)).toBe(0);
    expect(flophouseStageFromCalls(1)).toBe(1);
    expect(flophouseStageFromCalls(25)).toBe(3);
    expect(flophouseStageFromCalls(500)).toBe(6);

    expect(
      deriveWorldMode({ template: null, departmentsCount: 0, employeesCount: 0, readySubscriptionsCount: 0 }),
    ).toBe('empty_lot');
    expect(
      deriveWorldMode({ template: 'startup', departmentsCount: 3, employeesCount: 6, readySubscriptionsCount: 0 }),
    ).toBe('no_subscription');
    expect(
      deriveWorldMode({ template: 'startup', departmentsCount: 3, employeesCount: 6, readySubscriptionsCount: 2 }),
    ).toBe('active');
  });

  it('classifies all 76 Hornhoof template roles deterministically with head/checker/executor/turnkey/ruler invariants', () => {
    const rolesDir = join(process.cwd(), '../../templates/roles');
    const diskRoles: string[] = [];
    for (const dept of readdirSync(rolesDir)) {
      for (const file of readdirSync(join(rolesDir, dept))) {
        if (file.endsWith('.md')) diskRoles.push(file.slice(0, -3));
      }
    }
    diskRoles.sort();
    expect(diskRoles).toHaveLength(76);
    expect([...ALL_HORNHOOF_ROLE_KEYS].sort()).toEqual(diskRoles);

    for (const roleKey of diskRoles) {
      const info = classifyAgentRole({
        kind: roleKey.endsWith('-HEAD') ? 'head' : 'worker',
        roleKey,
        isTurnkey: false,
      });
      if (roleKey.endsWith('-HEAD')) {
        expect(info.roleClass, roleKey).toBe('head');
        expect(info.carriesStones, `${roleKey} never carries stones`).toBe(false);
      }
      expect(info.archetype.length).toBeGreaterThan(0);
    }

    /* Specific approved role archetypes from 00-ZADANIE.md appendix. */
    expect(classifyAgentRole({ kind: 'orchestrator', roleKey: null, isTurnkey: false })).toMatchObject({
      roleClass: 'ruler',
      archetype: 'ruler',
      carriesStones: false,
    });
    expect(classifyAgentRole({ kind: 'head', roleKey: 'DEV-HEAD', isTurnkey: false })).toMatchObject({
      roleClass: 'head',
      archetype: 'head',
      carriesStones: false,
    });
    expect(classifyAgentRole({ kind: 'head', roleKey: 'OPS-HEAD', isTurnkey: false })).toMatchObject({
      roleClass: 'head',
      archetype: 'guard_captain',
      carriesStones: false,
    });
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-ENG', isTurnkey: false })).toMatchObject({
      roleClass: 'executor',
      archetype: 'builder',
      carriesStones: true,
    });
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-REV', isTurnkey: false })).toMatchObject({
      roleClass: 'checker',
      archetype: 'checker',
      carriesStones: false,
      inspectsStones: true,
    });
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-TEST', isTurnkey: false })).toMatchObject({
      roleClass: 'checker',
      archetype: 'checker',
      inspectsStones: true,
    });
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-ARCH', isTurnkey: false })).toMatchObject({
      roleClass: 'executor',
      archetype: 'architect',
    });
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-FIX', isTurnkey: false }).archetype).toBe('firefighter');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-WATCH', isTurnkey: false }).archetype).toBe('patrol');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-BUGS', isTurnkey: false }).archetype).toBe('inspector_scout');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-INTEG', isTurnkey: false }).archetype).toBe('caravan_runner');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-ACCT', isTurnkey: false }).archetype).toBe('keykeeper');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'OPS-PROGRAM', isTurnkey: false }).archetype).toBe('machine_keeper');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-SEC', isTurnkey: false }).archetype).toBe('gate_guard');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-RED', isTurnkey: false }).archetype).toBe('red_team');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-OPS', isTurnkey: false }).archetype).toBe('road_builder');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'MKT-WRITE', isTurnkey: false }).archetype).toBe('scribe');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'VID-EDIT', isTurnkey: false }).archetype).toBe('artisan');
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'DEV-ENG', isTurnkey: true })).toMatchObject({
      roleClass: 'turnkey',
      archetype: 'turnkey_specialist',
      carriesStones: true,
    });

    /* Unknown custom role gracefully falls back by class. */
    expect(classifyAgentRole({ kind: 'worker', roleKey: 'CUSTOM-FOO', isTurnkey: false })).toMatchObject({
      roleClass: 'executor',
      archetype: 'builder',
    });
  });

  it('derives all 7 live resident states and outfit tiers 1..5 cleanly', () => {
    expect(HUMAN_WAKE_COOLDOWN_MS).toBeGreaterThanOrEqual(30_000);
    expect(outfitTierFromLevel(1)).toBe(1);
    expect(outfitTierFromLevel(4)).toBe(2);
    expect(outfitTierFromLevel(6)).toBe(3);
    expect(outfitTierFromLevel(10)).toBe(4);
    expect(outfitTierFromLevel(25)).toBe(5);

    expect(
      deriveResidentLiveState({
        machineOnline: false,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: true,
        waitingForHuman: true,
        isWorking: true,
        recentlyLeveledUp: false,
      }),
    ).toBe('machine_offline');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: true,
        hasFailedTurn: false,
        waitingForHuman: false,
        isWorking: true,
        recentlyLeveledUp: false,
      }),
    ).toBe('exhausted');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: true,
        waitingForHuman: false,
        isWorking: false,
        recentlyLeveledUp: false,
      }),
    ).toBe('turn_failed');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: false,
        waitingForHuman: true,
        isWorking: false,
        recentlyLeveledUp: false,
      }),
    ).toBe('waiting_human');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: false,
        waitingForHuman: false,
        isWorking: true,
        recentlyLeveledUp: true,
      }),
    ).toBe('working');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: false,
        waitingForHuman: false,
        isWorking: false,
        recentlyLeveledUp: true,
      }),
    ).toBe('upgrading_home');

    expect(
      deriveResidentLiveState({
        machineOnline: true,
        allRestingNoSubscription: false,
        subscriptionExhausted: false,
        hasFailedTurn: false,
        waitingForHuman: false,
        isWorking: false,
        recentlyLeveledUp: false,
      }),
    ).toBe('idle');
  });

  it('extracts the earliest future reset of the part of a plan that its employees run on, and the end of its limit', () => {
    const now = Date.parse('2026-11-22T10:00:00.000Z');
    const limitsUpdatedAt = '2026-11-22T09:58:00.000Z';
    const windows = [
      { name: 'five_hour', utilization: 0.7, resetsAt: '2026-11-22T14:00:00.000Z' },
      { name: 'seven_day', utilization: 0.3, resetsAt: '2026-11-26T10:00:00.000Z' },
    ];
    expect(nextSubscriptionResetAt({ limits: { status: 'allowed', windows }, limitsUpdatedAt }, now)).toBe('2026-11-22T14:00:00.000Z');
    /* The reset is that of the window whose share is shown: the fullest, here the week. */
    const week = [{ ...windows[0]!, utilization: 0.2 }, windows[1]!];
    expect(nextSubscriptionResetAt({ limits: { status: 'allowed', windows: week }, limitsUpdatedAt }, now)).toBe('2026-11-26T10:00:00.000Z');
    /* At its limit it says when the limit ends, as the plan's card does: the last of the full windows. */
    const full = [{ ...windows[0]! }, { ...windows[1]!, utilization: 1 }];
    expect(nextSubscriptionResetAt({ limits: { status: 'rejected', windows: full }, limitsUpdatedAt }, now)).toBe('2026-11-26T10:00:00.000Z');
    expect(nextSubscriptionResetAt({ limits: null, limitsUpdatedAt: null }, now)).toBeNull();
  });

  it("measures a plan with model groups by the group its employees run on", () => {
    const now = Date.parse('2026-11-22T10:00:00.000Z');
    const week = (utilization: number, resetsAt: string) => [{ name: 'seven_day', utilization, resetsAt }];
    const opus = { name: 'opus', status: 'rejected' as const, windows: week(1, '2026-11-23T10:00:00.000Z') };
    const pro = { name: 'pro', status: 'allowed' as const, windows: week(0.2, '2026-11-24T10:00:00.000Z') };
    const plan = (...models: string[]) => ({
      status: 'ready',
      provider: 'antigravity' as const,
      agents: models.map(model => ({ model })),
      limits: { status: 'rejected' as const, windows: opus.windows, groups: [pro, opus] },
      limitsUpdatedAt: '2026-11-22T09:58:00.000Z',
    });
    expect(subscriptionFullness(plan('pro-1'), now)).toEqual({ fullness: 0.8, exhausted: false, active: true });
    expect(nextSubscriptionResetAt(plan('pro-1'), now)).toBe('2026-11-24T10:00:00.000Z');
    expect(subscriptionFullness(plan('pro-1', 'opus-1'), now)).toEqual({ fullness: 0, exhausted: true, active: true });
    expect(nextSubscriptionResetAt(plan('pro-1', 'opus-1'), now)).toBe('2026-11-23T10:00:00.000Z');

    /* With nobody on a known group a plan has room while one group has, shown by the provider's own group or the first. */
    expect(limitState(plan(), now)).toEqual({ group: pro, reached: false, resetsAt: null });
    const gemini = { ...pro, name: 'Gemini', windows: week(0.4, '2026-11-25T10:00:00.000Z') };
    expect(limitState({ ...plan(), limits: { ...plan().limits, groups: [opus, gemini] } }, now)).toEqual({ group: gemini, reached: false, resetsAt: null });
    const proOut = { ...pro, status: 'rejected' as const, windows: week(1, '2026-11-24T10:00:00.000Z') };
    expect(limitState({ ...plan(), limits: { ...plan().limits, groups: [proOut, opus] } }, now)).toEqual({ group: opus, reached: true, resetsAt: '2026-11-23T10:00:00.000Z' });
    /* Nor is it shown by a group at its limit while another has room, the provider's own one either. */
    const geminiOut = { ...gemini, status: 'rejected' as const, windows: week(1, '2026-11-25T10:00:00.000Z') };
    expect(limitState({ ...plan(), limits: { ...plan().limits, groups: [geminiOut, pro] } }, now)).toEqual({ group: pro, reached: false, resetsAt: null });

    /* One on a model of no group goes by the plan's own limits, so it waits on any group at its limit. */
    for (const model of ['', 'mystery-9']) {
      expect(limitState(plan('pro-1', model), now)).toEqual({ group: opus, reached: true, resetsAt: '2026-11-23T10:00:00.000Z' });
      expect(subscriptionFullness(plan('pro-1', model), now)).toEqual({ fullness: 0, exhausted: true, active: true });
    }
  });

  it('says what a plan has used as its card does: the fullest window of the part that speaks for it', () => {
    const now = Date.parse('2026-11-22T10:00:00.000Z');
    const read = '2026-11-22T09:58:00.000Z';
    const window = (name: string, utilization: number | null, resetsAt: string | null) => ({ name, utilization, resetsAt });
    const opus = { name: 'opus', status: 'rejected' as const, windows: [window('five_hour', null, null), window('seven_day', 1, '2026-11-23T10:00:00.000Z')] };
    const pro = { name: 'pro', status: 'allowed' as const, windows: [window('five_hour', 0.2, '2026-11-22T14:00:00.000Z'), window('seven_day', 0.3, '2026-11-24T10:00:00.000Z')] };
    const plan = (model: string, groups = [pro, opus]) => ({
      status: 'ready',
      kind: 'personal',
      provider: 'antigravity' as const,
      agents: [{ model }],
      limits: { status: 'rejected' as const, windows: opus.windows, groups },
      limitsUpdatedAt: read,
    });
    expect(subscriptionShare(plan('opus-1'), now)).toEqual({ group: 'opus', used: 1, reached: true, readAt: null });
    expect(subscriptionShare(plan('pro-1'), now)).toEqual({ group: 'pro', used: 0.3, reached: false, readAt: null });
    expect(nextSubscriptionResetAt(plan('pro-1'), now)).toBe('2026-11-24T10:00:00.000Z');

    /* While refused, the share follows the refusal window rather than an open or expired window (#2351). */
    const quiet = { ...opus, windows: [opus.windows[0]!, window('seven_day', 0.4, '2026-11-23T10:00:00.000Z')] };
    expect(subscriptionShare(plan('opus-1', [pro, quiet]), now)).toEqual({ group: 'opus', used: null, reached: true, readAt: null });
    const silent = { ...opus, windows: [opus.windows[0]!] };
    expect(subscriptionShare(plan('opus-1', [pro, silent]), now)).toEqual({ group: 'opus', used: null, reached: true, readAt: null });
    const blockedFive = {
      ...opus,
      windows: [window('five_hour', null, '2026-11-22T14:00:00.000Z'), window('seven_day', 0.4, '2026-11-24T10:00:00.000Z')],
    };
    expect(subscriptionShare(plan('opus-1', [pro, blockedFive]), now)).toEqual({ group: 'opus', used: null, reached: true, readAt: null });
    expect(nextSubscriptionResetAt(plan('opus-1', [pro, blockedFive]), now)).toBe('2026-11-22T14:00:00.000Z');
    const expiredFullest = {
      ...opus,
      windows: [window('five_hour', 0.85, '2026-11-22T09:59:00.000Z'), window('seven_day', 0.4, '2026-11-24T10:00:00.000Z')],
    };
    expect(subscriptionShare(plan('opus-1', [pro, expiredFullest]), now)).toEqual({ group: 'opus', used: 0.4, reached: true, readAt: null });
    expect(nextSubscriptionResetAt(plan('opus-1', [pro, expiredFullest]), now)).toBe('2026-11-24T10:00:00.000Z');
    /* Of two windows that stop it, the share is of the one the refusal waits on, the last to reset, in either order. */
    const unknownFive = window('five_hour', null, '2026-11-22T14:00:00.000Z'), fullWeek = window('seven_day', 1, '2026-11-24T10:00:00.000Z');
    for (const windows of [[unknownFive, fullWeek], [fullWeek, unknownFive]]) {
      const twoStops = { ...opus, windows };
      expect(subscriptionShare(plan('opus-1', [pro, twoStops]), now)).toEqual({ group: 'opus', used: 1, reached: true, readAt: null });
      expect(nextSubscriptionResetAt(plan('opus-1', [pro, twoStops]), now)).toBe('2026-11-24T10:00:00.000Z');
    }

    /* An old reading, or a window that started over since, keeps its share and says when it was read. */
    const later = Date.parse('2026-11-23T12:00:00.000Z');
    expect(subscriptionShare(plan('pro-1'), later)).toEqual({ group: 'pro', used: 0.3, reached: false, readAt: read });
    expect(nextSubscriptionResetAt(plan('pro-1'), later)).toBeNull();
    const over = { ...pro, windows: [window('seven_day', 0.9, '2026-11-22T09:59:00.000Z')] };
    expect(subscriptionShare({ ...plan('pro-1', [over, opus]), limitsUpdatedAt: new Date(read) }, now)).toEqual({ group: 'pro', used: 0.9, reached: false, readAt: read });

    /* A plan with one limit for all names no group; one that does not work, or an API key, has no share. */
    const one = { ...plan('pro-1'), limits: { status: 'allowed' as const, windows: pro.windows } };
    expect(subscriptionShare(one, now)).toEqual({ group: null, used: 0.3, reached: false, readAt: null });
    const none = { group: null, used: null, reached: false, readAt: null };
    expect(subscriptionShare({ ...one, status: 'needs_login' }, now)).toEqual(none);
    expect(subscriptionShare({ ...one, kind: 'api_key' }, now)).toEqual(none);
    expect(subscriptionShare({ ...one, limits: null, limitsUpdatedAt: null }, now)).toEqual(none);
  });
});
