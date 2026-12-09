import { describe, expect, it } from 'vitest';
import { UNKNOWN_WINDOW, type Limits } from '@hornhoof/protocol';
import { LIMIT_PROBE_MS, limitUntil, modelLimitUntil, refusedLimits } from '../src/modules/conversation/limits.js';

/* What a turn that ended on a refusal for the plan's usage limit leaves of the plan's limits (#1589): the window it names
   is full until the time the program gives, the reset the plan said before, or a quarter of an hour; on a plan that keeps
   its limits by model group, the group of the turn's model and the plan's window fill, and the other groups keep theirs.
   Made-up numbers. */
const NOW = Date.parse('2099-11-19T20:00:00.000Z');
const at = (hours: number) => new Date(NOW + hours * 3_600_000).toISOString();
const REFUSAL = 'Error: 429 usage limit reached for this plan';

const gemini = { name: 'Gemini Models', about: 'Models within this group: Gemini Flash, Gemini Pro', status: 'allowed' as const, windows: [{ name: 'five_hour', utilization: 0.1, resetsAt: at(3) }, { name: 'seven_day', utilization: 0.06, resetsAt: at(100) }], complete: true };
const others = { name: 'Claude and GPT models', about: 'Models within this group: Claude Opus, Claude Sonnet, GPT-OSS', status: 'allowed' as const, windows: [{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 0.9, resetsAt: at(60) }], complete: true };
const grouped = (planWeek: Limits['windows'][number]): Limits => ({ status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, planWeek], complete: true, groups: [gemini, others] });

describe('refusedLimits', () => {
  it('leaves the limits alone for a turn that ended on anything but its limit', () => {
    expect(refusedLimits('all done', grouped(others.windows[1]!), NOW)).toBeNull();
  });

  it('fills the window the refusal names until the time the program gives, else the reset said before, else a quarter of an hour', () => {
    expect(refusedLimits(`${REFUSAL}. Try again in 2h 30m.`, null, NOW)).toEqual({ status: 'rejected', windows: [{ name: 'five_hour', utilization: 1, resetsAt: at(2.5) }] });
    const plan: Limits = { status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: at(1) }, { name: 'seven_day', utilization: 0.2, resetsAt: at(50) }] };
    expect(refusedLimits(`${REFUSAL}: weekly`, plan, NOW)).toEqual({ status: 'rejected', windows: [plan.windows[0], { name: 'seven_day', utilization: 1, resetsAt: at(50) }] });
    expect(refusedLimits('no words of a limit', { ...plan, windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: at(-1) }] }, NOW, true)).toEqual({ status: 'rejected', windows: [{ name: 'five_hour', utilization: 1, resetsAt: new Date(NOW + LIMIT_PROBE_MS).toISOString() }] });
  });

  it("fills the group of the turn's model and the plan's window, and leaves the other groups as they are", () => {
    const planWeek = { name: 'seven_day', utilization: 0.9, resetsAt: at(60) };
    const after = refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(planWeek), NOW, false, 'claude-sonnet-5-5')!;
    expect(after.groups).toEqual([gemini, { ...others, status: 'rejected', windows: [others.windows[0], { name: 'seven_day', utilization: 1, resetsAt: at(70) }] }]);
    expect(after.status).toBe('rejected');
    expect(after.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
  });

  it("keeps the plan's window that another group holds full until later, and fills it where it is full only until sooner", () => {
    const later = { name: 'seven_day', utilization: 1, resetsAt: at(90) };
    expect(refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(later), NOW, false, 'gemini-4-argon')!.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, later]);
    const sooner = { name: 'seven_day', utilization: 1, resetsAt: at(30) };
    expect(refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(sooner), NOW, false, 'gemini-4-argon')!.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
    const notFull = { name: 'seven_day', utilization: 0.5, resetsAt: at(90) };
    expect(refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(notFull), NOW, false, 'gemini-4-argon')!.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
    const unknown = { name: 'seven_day', utilization: null, resetsAt: at(90) };
    expect(refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(unknown), NOW, false, 'gemini-4-argon')!.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
    const noTime = { name: 'seven_day', utilization: 1, resetsAt: null };
    expect(refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(noTime), NOW, false, 'gemini-4-argon')!.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
  });

  it('fills only the plan for a model of no known group, as before', () => {
    const planWeek = { name: 'seven_day', utilization: 0.9, resetsAt: at(60) };
    const after = refusedLimits(`${REFUSAL}: weekly. Try again in 70h.`, grouped(planWeek), NOW, false, 'kimi-k3')!;
    expect(after.groups).toEqual([gemini, others]);
    expect(after.windows).toEqual([{ name: 'five_hour', utilization: 0.5, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(70) }]);
  });
});

/* #2149: a Codex refusal that names no window is no five hours. Its window is unknown; the time the provider gives is its
   reset, and with none Hornhoof tries the plan again after a quarter of an hour, a probe that is no reset of the provider.
   A time the node read from the provider's own answer comes first. Other programs keep their five hours, above. Made-up
   numbers. */
describe('a Codex refusal that names no window (#2149)', () => {
  const codex = (said?: { window?: string; resetsAt?: string }) => ({ provider: 'codex', ...(said ? { said } : {}) });
  const probe = new Date(NOW + LIMIT_PROBE_MS).toISOString();
  const unknown = (resetsAt: string | null) => ({ name: UNKNOWN_WINDOW, utilization: 1, resetsAt });

  it('fills a window of unknown length until a probe a quarter of an hour on, not five hours', () => {
    const after = refusedLimits("You've hit your usage limit. Try again later.", null, NOW, true, null, codex())!;
    expect(after).toEqual({ status: 'rejected', windows: [unknown(null)], probeAt: probe });
    expect(after.windows.map(w => w.name)).not.toContain('five_hour');
    expect(limitUntil(after, new Date(NOW), NOW)).toBe(probe);
    /* Past the probe the plan takes a turn again, which tells whether the limit is over. */
    expect(limitUntil(after, new Date(NOW), NOW + LIMIT_PROBE_MS + 1)).toBeNull();
  });

  it('takes the time the program gives as the reset of the unknown window, with no probe', () => {
    expect(refusedLimits(`${REFUSAL}. Try again in 2h 30m.`, null, NOW, false, null, codex())).toEqual({ status: 'rejected', windows: [unknown(at(2.5))] });
  });

  it('keeps the weeks and the five hours its words name', () => {
    const plan: Limits = { status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: at(1) }, { name: 'seven_day', utilization: 0.2, resetsAt: at(50) }] };
    expect(refusedLimits(`${REFUSAL}: weekly`, plan, NOW, false, null, codex())).toEqual({ status: 'rejected', windows: [plan.windows[0], { name: 'seven_day', utilization: 1, resetsAt: at(50) }] });
    expect(refusedLimits('Error: 5-hour limit reached. Try again in 2h 30m.', plan, NOW, false, null, codex())).toEqual({ status: 'rejected', windows: [plan.windows[1], { name: 'five_hour', utilization: 1, resetsAt: at(2.5) }] });
  });

  it("takes the window and reset the node read from the provider's answer, over the words", () => {
    const plan: Limits = { status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: at(1) }, { name: 'seven_day', utilization: 0.9, resetsAt: at(50) }] };
    const said = { window: 'seven_day', resetsAt: at(30) };
    expect(refusedLimits("You've hit your usage limit. Try again later.", plan, NOW, true, null, codex(said))).toEqual({ status: 'rejected', windows: [plan.windows[0], { name: 'seven_day', utilization: 1, resetsAt: at(30) }] });
    /* A reset with no window: the window stays unknown, and the reset is the provider's, so no probe. */
    expect(refusedLimits("You've hit your usage limit. Try again at Dec 9th, 2099 3:45 PM.", null, NOW, true, null, codex({ resetsAt: at(20) }))).toEqual({ status: 'rejected', windows: [unknown(at(20))] });
  });

  it("takes no reset the provider said that is already past: the time of the refusal's words, or the reset said before, else the window is unknown until a probe", () => {
    expect(refusedLimits("You've hit your usage limit.", null, NOW, true, null, codex({ resetsAt: at(-1) }))).toEqual({ status: 'rejected', windows: [unknown(null)], probeAt: probe });
    expect(refusedLimits("You've hit your usage limit. Try again in 2h.", null, NOW, true, null, codex({ resetsAt: at(-1) }))).toEqual({ status: 'rejected', windows: [unknown(at(2))] });
    const week: Limits = { status: 'allowed', windows: [{ name: 'seven_day', utilization: 0.9, resetsAt: at(50) }] };
    expect(refusedLimits("You've hit your usage limit.", week, NOW, true, null, codex({ window: 'seven_day', resetsAt: at(-1) }))).toEqual({ status: 'rejected', windows: [{ name: 'seven_day', utilization: 1, resetsAt: at(50) }] });
  });

  it('ends the probe of a refusal with the next one that says its reset', () => {
    const first = refusedLimits("You've hit your usage limit.", null, NOW, true, null, codex())!;
    expect(refusedLimits("You've hit your usage limit. Try again in 3h.", first, NOW, true, null, codex())).toEqual({ status: 'rejected', windows: [unknown(at(3))] });
  });

  it('fills the group of the model with the unknown window, and the plan, as a named window does', () => {
    const after = refusedLimits("You've hit your usage limit. Try again later.", grouped({ name: 'seven_day', utilization: 0.9, resetsAt: at(60) }), NOW, true, 'claude-sonnet-5-5', codex())!;
    expect(after.groups).toEqual([gemini, { ...others, status: 'rejected', windows: [...others.windows, unknown(null)], probeAt: probe }]);
    expect(after).toMatchObject({ status: 'rejected', probeAt: probe });
    expect(after.windows).toContainEqual(unknown(null));
    const plan = { limits: after, limitsUpdatedAt: new Date(NOW) };
    expect(modelLimitUntil(plan, 'claude-sonnet-5-5', NOW)).toBe(probe);
    expect(modelLimitUntil(plan, 'gemini-4-argon', NOW)).toBeNull();
  });

  it("keeps another program's refusal that names no window at five hours, with the quarter hour as its reset", () => {
    for (const provider of ['claude', 'kimi', 'antigravity']) {
      expect(refusedLimits("You've hit your usage limit.", null, NOW, true, null, { provider })).toEqual({ status: 'rejected', windows: [{ name: 'five_hour', utilization: 1, resetsAt: probe }] });
    }
  });
});

